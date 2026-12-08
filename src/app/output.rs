//! Shell output: markers, finished blocks, live saves, agent status and resume reports.

use super::*;

impl App {
    pub(super) fn on_output(&mut self, bytes: &[u8]) -> Result<()> {
        for piece in self.scanner.feed(bytes) {
            self.emu.advance(&piece.bytes);
            self.answer_emulator()?;
            if piece.marker == Some(Marker::StatusQuery) {
                // Only agents ask whether the terminal shows agent status: one runs now.
                self.agent_started();
                self.answer_status_query()?;
                continue;
            }
            if let Some(Marker::Resume(body)) = &piece.marker {
                self.on_resume_report(body)?;
                continue;
            }
            if let Some(Marker::Forward(sequence)) = &piece.marker {
                write_outer(sequence);
                self.agent_status_sent |= sequence.starts_with(b"\x1b]7501;");
                continue;
            }
            if let Some(Marker::Title(title)) = &piece.marker {
                if self.tracker.state() == ShellState::Running {
                    set_outer_title(title);
                }
                continue;
            }
            if let Some(marker) = piece.marker {
                let events = self.tracker.on_marker(marker, &mut self.emu, now_ms());
                for event in events {
                    self.on_tracker(event)?;
                }
            }
        }
        if self.tracker.state() == ShellState::Running {
            self.save_live_block(false);
        }
        Ok(())
    }

    /// Replies the emulator produced (cursor position reports and the like) go back to the shell.
    pub(super) fn answer_emulator(&mut self) -> Result<()> {
        for event in self.emu.drain_events() {
            match event {
                TermEvent::PtyWrite(text) => self.shell.write(text.as_bytes())?,
                TermEvent::ClipboardStore(_, text) => self.clipboard.copy(&text),
                _ => {}
            }
        }
        Ok(())
    }

    pub(super) fn on_tracker(&mut self, event: TrackerEvent) -> Result<()> {
        match event {
            TrackerEvent::Finished(mut block) => {
                // The command ended on its own: nothing to start again after a restart.
                self.store.set_resume(&self.session.id, None)?;
                // An agent that ran in this command reported a status to Herdr: it has ended, and
                // its status goes with it (blockterm adds none of its own: the agent was the news).
                let agent_ran = std::mem::take(&mut self.agent_status_sent);
                if agent_ran {
                    write_outer(b"\x1b]7501;state=clear\x1b\\");
                }
                self.announce_end(&block.command, block.exit_code, agent_ran);
                set_outer_title("");
                // A folder-picker jump that worked leaves no block behind.
                if self.quiet_command.as_deref() == Some(block.command.as_str()) {
                    self.quiet_command = None;
                    if block.exit_code == Some(0) && block.output.is_empty() {
                        return Ok(());
                    }
                }
                // Saved without secrets; the screen keeps the original for this session.
                block.id = self.live_block_id.take();
                let saved = secrets::redact_block(&block);
                block.id = Some(self.store.save_block(&self.session.id, &saved)?);
                if block.command != crate::blocks::STARTUP_COMMAND {
                    self.suggester.record(&block.command);
                    self.store.add_history(
                        &self.session.id,
                        &Block {
                            id: block.id,
                            ..saved.clone()
                        },
                    )?;
                    if saved.command != block.command {
                        self.unredacted.insert(saved.command, block.command.clone());
                    }
                }
                self.running_finished(self.blocks.len());
                self.blocks.push(block);
                self.cache.push();
                if self.restart_pending {
                    self.restart_now();
                }
            }
            TrackerEvent::Started => {
                // Until the program sets its own: its name, so Herdr's pane header shows what
                // runs (Herdr sees only blockterm as the process).
                if let Some(running) = self.tracker.running() {
                    set_outer_title(&program_name(&running.command));
                    let command = running.command.clone();
                    self.label_runner("Run", &command);
                }
                self.live_block_id = None;
                self.last_live_save = now_ms();
                if let Some(running) = self.tracker.running() {
                    let command = running.command.clone();
                    self.announce_start(&command);
                }
            }
            TrackerEvent::Ready => {
                self.announce_prompt();
                self.load_shell_info();
                self.resume_program()?;
                self.next_request()?;
                self.highlighter.forget_paths();
            }
            TrackerEvent::CwdChanged(cwd) => {
                set_outer_folder(&cwd);
                self.store.touch_session(&self.session.id, &cwd, now_ms())?;
                herdr::report_resume(&self.session.id, &cwd);
            }
        }
        Ok(())
    }

    /// A program in the running command said how to start it again (Claude Code does, via the
    /// herdr-resume plugin). Only reports signed with our token count.
    pub(super) fn on_resume_report(&mut self, body: &[u8]) -> Result<()> {
        match resume::verify(body, &self.resume_token) {
            Some(resume::Report::Set { argv, cwd }) if self.tracker.running().is_some() => self
                .store
                .set_resume(&self.session.id, Some((&argv, cwd.as_deref()))),
            Some(resume::Report::Clear) => self.store.set_resume(&self.session.id, None),
            _ => Ok(()),
        }
    }

    /// Inside Herdr, says yes to a program asking whether agent status is shown, with Herdr's
    /// own answer, so the program reports (blockterm passes the reports on to Herdr).
    pub(super) fn answer_status_query(&mut self) -> Result<()> {
        if std::env::var_os("HC_TERMINAL_ID").is_none() {
            return Ok(()); // not in Herdr: no one would show the status
        }
        self.shell.write(
            b"\x1b]7501;?:states=idle,working,done,blocked,error:kinds=permission,question,auth\x1b\\",
        )
    }

    /// After a restart: starts the program that was still running, exactly as it asked.
    pub(super) fn resume_program(&mut self) -> Result<()> {
        let Some((argv, cwd)) = self.pending_resume.take() else {
            return Ok(());
        };
        let shell = self.shell.kind();
        let command = shell.command_line(&argv);
        let command = match cwd {
            Some(dir) if dir != self.tracker.cwd() => {
                shell.in_folder(std::path::Path::new(&dir), &command)
            }
            _ => command,
        };
        self.notify("Resuming what was running before");
        self.run_command(&command)
    }

    /// Saves the running command's output so far, so a power cut loses little.
    pub(super) fn save_live_block(&mut self, force: bool) {
        let now = now_ms();
        if !force && now - self.last_live_save < LIVE_SAVE_MS {
            return;
        }
        self.last_live_save = now;
        let Some(running) = self.tracker.running() else {
            return;
        };
        let mut block = secrets::redact_block(running);
        block.output =
            secrets::redact_lines(&self.tracker.live_output(&self.emu, MAX_STORED_LINES));
        block.id = self.live_block_id;
        if let Ok(id) = self.store.save_block(&self.session.id, &block) {
            self.live_block_id = Some(id);
        }
    }
}

/// Writes a sequence for the outer terminal (between frames: nothing else writes meanwhile).
pub(super) fn write_outer(bytes: &[u8]) {
    use std::io::Write;
    let mut out = std::io::stdout();
    let _ = out.write_all(bytes);
    let _ = out.flush();
}

/// Tells the terminal around blockterm where the shell is, so new tabs and splits there start in
/// the same folder: blockterm moves its own working directory along (Herdr asks the operating
/// system for it) and sends OSC 7 (which other terminals read).
pub(super) fn set_outer_folder(dir: &str) {
    let _ = std::env::set_current_dir(dir);
    let mut path = dir.replace('\\', "/");
    if !path.starts_with('/') {
        path.insert(0, '/'); // C:/Users → /C:/Users
    }
    let mut encoded = String::with_capacity(path.len());
    for b in path.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' | b':' => {
                encoded.push(b as char)
            }
            _ => encoded.push_str(&format!("%{b:02X}")),
        }
    }
    let host = std::env::var("HOSTNAME").unwrap_or_default();
    write_outer(format!("\x1b]7;file://{host}{encoded}\x1b\\").as_bytes());
}

pub(super) fn set_outer_title(title: &str) {
    let clean: String = title.chars().filter(|c| !c.is_control()).collect();
    write_outer(format!("\x1b]2;{clean}\x1b\\").as_bytes());
}

/// The program a command runs: its first word after variable assignments, `sudo` and the like,
/// without a path (`FOO=1 sudo /usr/bin/opencode run` → `opencode`).
pub(super) fn program_name(command: &str) -> String {
    pub(super) const SKIP: &[&str] = &[
        "sudo", "doas", "env", "exec", "nohup", "command", "time", "nice",
    ];
    command
        .split_whitespace()
        .find(|w| !w.contains('=') && !SKIP.contains(w) && !w.starts_with('-'))
        .map(|w| w.rsplit(['/', '\\']).next().unwrap_or(w).to_string())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn program_names() {
        assert_eq!(program_name("FOO=1 sudo /usr/bin/opencode run"), "opencode");
        assert_eq!(program_name("claude --resume x"), "claude");
        assert_eq!(program_name("cd -- /tmp && claude"), "cd");
    }
}
