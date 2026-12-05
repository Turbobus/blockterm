//! Blocks (a command with its output) and the tracker that cuts them out of the emulator,
//! driven by the shell's markers.

use alacritty_terminal::index::Line;

use crate::git;
use crate::terminal::emulator::{Anchor, Emulator};
use crate::terminal::markers::Marker;
use crate::terminal::styled::StyledLine;

pub const STARTUP_COMMAND: &str = "(shell startup)";

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    /// Row id in the store, once saved.
    pub id: Option<i64>,
    pub command: String,
    pub output: Vec<StyledLine>,
    pub cwd: String,
    pub git_branch: Option<String>,
    pub exit_code: Option<i32>,
    /// Unix milliseconds.
    pub started_at: i64,
    pub finished_at: Option<i64>,
    /// Output was longer than the emulator kept; the beginning is missing.
    pub truncated: bool,
    /// The output was removed from the store to keep it under its size limit.
    pub output_dropped: bool,
}

impl Block {
    pub fn duration_ms(&self, now: i64) -> i64 {
        self.finished_at.unwrap_or(now) - self.started_at
    }

    pub fn failed(&self) -> bool {
        matches!(self.exit_code, Some(code) if code != 0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellState {
    /// Started, no prompt yet (the shell is reading its startup files).
    Starting,
    /// Printing its prompt.
    Prompt,
    /// Waiting for a command.
    Ready,
    /// A command is running.
    Running,
}

#[derive(Debug, PartialEq)]
pub enum TrackerEvent {
    /// A block finished and should be kept.
    Finished(Block),
    /// A command started.
    Started,
    /// The shell waits for a command.
    Ready,
    CwdChanged(String),
}

pub struct Tracker {
    state: ShellState,
    cwd: String,
    /// Where zsh's (hidden) prompt ended, to read a command typed into zsh itself.
    prompt_end: Option<(Anchor, usize)>,
    /// What blockterm sent; used as the next block's command.
    pending_command: Option<String>,
    running: Option<Running>,
}

struct Running {
    block: Block,
    start: Anchor,
}

impl Tracker {
    pub fn new(cwd: String) -> Self {
        Self {
            state: ShellState::Starting,
            cwd,
            prompt_end: None,
            pending_command: None,
            running: None,
        }
    }

    pub fn state(&self) -> ShellState {
        self.state
    }

    pub fn cwd(&self) -> &str {
        &self.cwd
    }

    pub fn running(&self) -> Option<&Block> {
        self.running.as_ref().map(|r| &r.block)
    }

    /// The command text blockterm is about to send, so the block shows it exactly.
    pub fn expect_command(&mut self, command: String) {
        self.pending_command = Some(command);
    }

    pub fn on_marker(&mut self, marker: Marker, emu: &mut Emulator, now: i64) -> Vec<TrackerEvent> {
        let mut events = Vec::new();
        match marker {
            Marker::PromptStart => {
                if self.state == ShellState::Starting {
                    events.extend(self.startup_block(emu, now).map(TrackerEvent::Finished));
                }
                // A command that never reported its end (killed, `exec`): finish it anyway.
                if self.running.is_some() {
                    events.extend(self.finish(emu, None, now).map(TrackerEvent::Finished));
                }
                self.state = ShellState::Prompt;
            }
            Marker::PromptEnd => {
                let cursor = emu.cursor();
                self.prompt_end = Some((emu.anchor_at_cursor(), cursor.column.0));
                self.state = ShellState::Ready;
                events.push(TrackerEvent::Ready);
            }
            Marker::CommandStart => {
                let command = self
                    .pending_command
                    .take()
                    .unwrap_or_else(|| self.typed_command(emu));
                emu.clear_history();
                let block = Block {
                    id: None,
                    command,
                    output: Vec::new(),
                    git_branch: git::branch(&self.cwd),
                    cwd: self.cwd.clone(),
                    exit_code: None,
                    started_at: now,
                    finished_at: None,
                    truncated: false,
                    output_dropped: false,
                };
                self.running = Some(Running {
                    block,
                    start: emu.anchor_at_cursor(),
                });
                self.state = ShellState::Running;
                events.push(TrackerEvent::Started);
            }
            Marker::CommandEnd(code) => {
                events.extend(self.finish(emu, code, now).map(TrackerEvent::Finished));
            }
            Marker::Forward(_) | Marker::Resume(_) | Marker::StatusQuery | Marker::Title(_) => {} // handled by the app
            Marker::Cwd(dir) => {
                if dir != self.cwd {
                    self.cwd = dir.clone();
                    events.push(TrackerEvent::CwdChanged(dir));
                }
            }
        }
        events
    }

    /// The running block's output so far: at most the last `max_rows` rows.
    pub fn live_output(&self, emu: &Emulator, max_rows: usize) -> Vec<StyledLine> {
        let Some(running) = &self.running else {
            return Vec::new();
        };
        let (start, end, _) = output_range(emu, running.start);
        let start = start.max(end - max_rows as i32 + 1);
        trim_trailing_empty(emu.logical_lines(start, end))
    }

    fn finish(&mut self, emu: &Emulator, code: Option<i32>, now: i64) -> Option<Block> {
        let running = self.running.take()?;
        let (start, end, truncated) = output_range(emu, running.start);
        let mut block = running.block;
        block.output = trim_trailing_empty(emu.logical_lines(start, end));
        block.truncated = truncated;
        block.exit_code = code;
        block.finished_at = Some(now);
        self.state = ShellState::Prompt;
        Some(block)
    }

    fn startup_block(&self, emu: &Emulator, now: i64) -> Option<Block> {
        let cursor = emu.cursor();
        let end = if cursor.column.0 == 0 {
            cursor.line - 1
        } else {
            cursor.line
        };
        let output = trim_trailing_empty(emu.logical_lines(emu.topmost_line(), end));
        if output.iter().all(StyledLine::is_empty) {
            return None;
        }
        Some(Block {
            id: None,
            command: STARTUP_COMMAND.into(),
            output,
            cwd: self.cwd.clone(),
            git_branch: None,
            exit_code: None,
            started_at: now,
            finished_at: Some(now),
            truncated: false,
            output_dropped: false,
        })
    }

    /// The command zsh echoed after its prompt (typed into zsh rather than sent by blockterm).
    fn typed_command(&self, emu: &Emulator) -> String {
        let Some((anchor, column)) = self.prompt_end else {
            return String::new();
        };
        let Some(line) = emu.resolve(anchor) else {
            return String::new();
        };
        let until = emu.cursor().line - 1;
        emu.text_from(line, column, until)
    }
}

/// Rows from the block's start to the cursor; the cursor's row counts only if it has text.
fn output_range(emu: &Emulator, start: Anchor) -> (Line, Line, bool) {
    let cursor = emu.cursor();
    let end = if cursor.column.0 == 0 {
        cursor.line - 1
    } else {
        cursor.line
    };
    match emu.resolve(start) {
        Some(line) => (line, end, false),
        None => (emu.topmost_line(), end, true),
    }
}

fn trim_trailing_empty(mut lines: Vec<StyledLine>) -> Vec<StyledLine> {
    while lines.last().is_some_and(StyledLine::is_empty) {
        lines.pop();
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::emulator::Size;
    use crate::terminal::markers::Scanner;

    /// Feeds shell output through the scanner, emulator and tracker, like the app does.
    fn run(tracker: &mut Tracker, emu: &mut Emulator, input: &[u8]) -> Vec<TrackerEvent> {
        let mut scanner = Scanner::default();
        let mut events = Vec::new();
        for piece in scanner.feed(input) {
            emu.advance(&piece.bytes);
            if let Some(marker) = piece.marker {
                events.extend(tracker.on_marker(marker, emu, 1000));
            }
        }
        events
    }

    fn finished(events: Vec<TrackerEvent>) -> Vec<Block> {
        events
            .into_iter()
            .filter_map(|e| {
                if let TrackerEvent::Finished(b) = e {
                    Some(b)
                } else {
                    None
                }
            })
            .collect()
    }

    #[test]
    fn cuts_a_block_between_command_markers() {
        let mut emu = Emulator::new(Size {
            columns: 40,
            lines: 10,
        });
        let mut tracker = Tracker::new("/tmp".into());
        run(&mut tracker, &mut emu, b"\x1b]133;A\x07\x1b]133;B\x07");
        tracker.expect_command("ls".into());
        let events = run(
            &mut tracker,
            &mut emu,
            b"ls\r\n\x1b]133;C\x07one\r\n\x1b[32mtwo\x1b[0m\r\n\x1b]133;D;0\x07\x1b]133;A\x07",
        );
        let blocks = finished(events);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].command, "ls");
        assert_eq!(blocks[0].exit_code, Some(0));
        let text: Vec<String> = blocks[0].output.iter().map(|l| l.plain_text()).collect();
        assert_eq!(text, vec!["one", "two"]);
    }

    #[test]
    fn reads_a_command_typed_into_zsh_and_keeps_long_output() {
        let mut emu = Emulator::new(Size {
            columns: 20,
            lines: 5,
        });
        let mut tracker = Tracker::new("/tmp".into());
        run(&mut tracker, &mut emu, b"\x1b]133;A\x07\x1b]133;B\x07");
        let mut out = b"seq 30\r\n\x1b]133;C\x07".to_vec();
        for i in 1..=30 {
            out.extend(format!("{i}\r\n").as_bytes());
        }
        out.extend(b"\x1b]133;D;0\x07");
        let blocks = finished(run(&mut tracker, &mut emu, &out));
        assert_eq!(blocks[0].command, "seq 30");
        assert_eq!(blocks[0].output.len(), 30);
        assert_eq!(blocks[0].output[29].plain_text(), "30");
    }

    #[test]
    fn startup_output_becomes_its_own_block() {
        let mut emu = Emulator::new(Size {
            columns: 40,
            lines: 10,
        });
        let mut tracker = Tracker::new("/tmp".into());
        let blocks = finished(run(
            &mut tracker,
            &mut emu,
            b"zshrc: oops\r\n\x1b]133;A\x07\x1b]133;B\x07",
        ));
        assert_eq!(blocks[0].command, STARTUP_COMMAND);
        assert_eq!(blocks[0].output[0].plain_text(), "zshrc: oops");
    }

    #[test]
    fn output_without_trailing_newline_is_kept() {
        let mut emu = Emulator::new(Size {
            columns: 40,
            lines: 10,
        });
        let mut tracker = Tracker::new("/tmp".into());
        run(&mut tracker, &mut emu, b"\x1b]133;A\x07\x1b]133;B\x07");
        tracker.expect_command("printf x".into());
        let blocks = finished(run(
            &mut tracker,
            &mut emu,
            b"printf x\r\n\x1b]133;C\x07x\x1b]133;D;0\x07",
        ));
        assert_eq!(blocks[0].output[0].plain_text(), "x");
    }
}
