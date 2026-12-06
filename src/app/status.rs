//! What blockterm tells the terminal around it about its commands, in the standard ways, so any
//! terminal that understands them can show it:
//! - agent status (OSC 7501, as coding agents report it; Herdr shows it like an agent's):
//!   `working` while a command runs, then `done`, also when it failed (Herdr would show
//!   `error` as needing the person; the exit code shows in the block). A runner reports every
//!   command; an ordinary blockterm only commands that run longer than LONG_COMMAND_MS, so `ls`
//!   and the like don't turn into news;
//! - command marks (OSC 133): the prompt is ready (A, B), a command starts (C), and ends with
//!   its exit code (D).
//!
//! These describe blockterm's own commands, one set per command, not the inner shell's raw
//! marks (which also come for redrawn prompts, and for blockterm's own startup and quiet `cd`).
//!
//! An agent running in the command (Claude Code, Codex, …) speaks for it: blockterm then reports
//! no status of its own, or Herdr would show a running blockterm command instead of the agent.
//! An agent is recognised when it asks whether the terminal shows agent status, when it reports
//! one, or by its program's name (KNOWN_AGENTS: for agents that do neither at first).

use super::output::{program_name, write_outer};
use super::*;

/// How long a command runs before an ordinary blockterm reports it.
const LONG_COMMAND_MS: i64 = 2_000;

/// Coding agents by program name.
const KNOWN_AGENTS: &[&str] = &[
    "claude",
    "codex",
    "opencode",
    "gemini",
    "aider",
    "goose",
    "crush",
    "amp",
    "cursor-agent",
    "qwen",
    "droid",
    "copilot",
    "kiro-cli",
    "omp",
];

impl App {
    /// A command the person ran, as opposed to blockterm's startup step or a folder-picker jump.
    fn is_person_command(&self, command: &str) -> bool {
        command != crate::blocks::STARTUP_COMMAND && self.quiet_command.as_deref() != Some(command)
    }

    pub(super) fn announce_prompt(&self) {
        write_outer(b"\x1b]133;A\x1b\\\x1b]133;B\x1b\\");
    }

    pub(super) fn announce_start(&mut self, command: &str) {
        self.status_sent = false;
        if self.is_person_command(command) {
            write_outer(b"\x1b]133;C\x1b\\");
            if KNOWN_AGENTS.contains(&program_name(command).as_str()) {
                self.agent_status_sent = true;
            } else if self.runner {
                self.report_working();
            }
        }
    }

    /// An agent turned out to run in the command (it asked about agent status): from now on it
    /// reports; a status blockterm already sent for the command is taken back.
    pub(super) fn agent_started(&mut self) {
        self.agent_status_sent = true;
        if std::mem::take(&mut self.status_sent) {
            write_outer(b"\x1b]7501;state=clear\x1b\\");
        }
    }

    /// Called while a command runs: an ordinary blockterm reports it once it has run long.
    pub(super) fn announce_long_command(&mut self) {
        let Some(running) = self.tracker.running() else {
            return;
        };
        let long = now_ms() - running.started_at >= LONG_COMMAND_MS;
        if long
            && !self.status_sent
            && !self.agent_status_sent
            && self.is_person_command(&running.command.clone())
        {
            self.report_working();
        }
    }

    /// `agent_ran`: a program in the command reported its own status (then blockterm adds none).
    pub(super) fn announce_end(&mut self, command: &str, exit: Option<i32>, agent_ran: bool) {
        if self.is_person_command(command) {
            let code = exit.map(|c| c.to_string()).unwrap_or_default();
            write_outer(format!("\x1b]133;D;{code}\x1b\\").as_bytes());
            // Only a command that was reported as working gets its result reported. A failed
            // command is "done" too: Herdr shows "error" as needing the person, and the exit code
            // already shows in the block and on the task chip.
            if std::mem::take(&mut self.status_sent) && !agent_ran {
                self.report_state("done");
            }
        }
    }

    fn report_working(&mut self) {
        self.status_sent = true;
        self.report_state("working");
    }

    /// Agent status, as agents report it (Herdr shows it in its sidebar, tabs and taskbar).
    pub(super) fn report_state(&self, state: &str) {
        write_outer(format!("\x1b]7501;state={state}:app=blockterm\x1b\\").as_bytes());
    }
}
