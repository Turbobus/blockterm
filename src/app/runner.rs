//! Commands handed to this blockterm from outside: the first one from `--run`/`--edit`, later
//! ones through the inbox (`crate::inbox`). A runner (`--runner`, started by the Herdr menu for a
//! session) also names what it does on its Herdr terminal, for the session's taskbar.

use super::*;
use crate::inbox::{self, Request};

impl App {
    /// Picks up requests sent to this terminal since the last look.
    pub(super) fn check_inbox(&mut self) {
        let Some(terminal) = &self.own_terminal else {
            return;
        };
        let new = inbox::take(&self.data_dir, terminal);
        if new.is_empty() {
            return;
        }
        self.requests.extend(new);
        self.dirty = true;
        if self.tracker.state() == ShellState::Ready {
            let _ = self.next_request();
        }
    }

    /// Runs or shows the next request, when the shell is free for it.
    pub(super) fn next_request(&mut self) -> Result<()> {
        if self.tracker.state() != ShellState::Ready || self.passthrough() {
            return Ok(());
        }
        let Some(Request { command, run }) = self.requests.pop_front() else {
            return Ok(());
        };
        self.close_history(false);
        self.file_tree = None;
        if run {
            self.run_command(&command)
        } else {
            // Waiting for the person to edit and run it: idle, named as an edit.
            self.editor.set_text(&command);
            self.label_runner("Edit", &command);
            self.report_state("idle");
            Ok(())
        }
    }

    /// A runner names what it does on its Herdr terminal (label `blockterm.task`, e.g.
    /// "Run: make test"), so the session's taskbar can show it while the runner has no pane.
    pub(super) fn label_runner(&self, verb: &str, command: &str) {
        let (true, Some(terminal)) = (self.runner, &self.own_terminal) else {
            return;
        };
        let first_line = command.lines().next().unwrap_or_default();
        let short: String = first_line.chars().take(60).collect();
        // In the background: hc talks to Herdr, which must not hold up the screen.
        let child = std::process::Command::new("hc")
            .args([
                "label",
                terminal,
                &format!("blockterm.task={verb}: {short}"),
            ])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
        if let Ok(mut child) = child {
            std::thread::spawn(move || child.wait());
        }
    }
}
