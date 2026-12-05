//! Restarting into an update: the green notice on the input box, and a restart that brings the
//! same session back (blocks, folder, what was typed). See `crate::update` for installing.

use super::*;

/// How often the app looks for an update another blockterm (or its own updater) installed.
const UPDATE_LOOK_MS: i64 = 30_000;

/// How `App::run` ended.
pub enum Exit {
    Quit,
    /// Start this program in place of blockterm, reopening the session.
    Restart {
        program: std::path::PathBuf,
        session: String,
        input: String,
    },
}

impl App {
    /// Notices an installed update (written to `update.json` by whichever blockterm installed it).
    pub(super) fn look_for_update(&mut self, now: i64) {
        if now - self.update_looked_at < UPDATE_LOOK_MS {
            return;
        }
        self.update_looked_at = now;
        let ready = crate::update::ready(&self.data_dir);
        if ready != self.update {
            self.update = ready;
            self.dirty = true;
        }
    }

    /// The notice was clicked: restart now, or once the running command is done.
    pub(super) fn request_restart(&mut self) {
        if self.update.is_none() {
            return;
        }
        if self.tracker.state() == ShellState::Running {
            self.restart_pending = true;
        } else {
            self.restart_now();
        }
    }

    /// Ends the app so `cli` can start the new version with this session.
    pub(super) fn restart_now(&mut self) {
        let Some(update) = &self.update else {
            return;
        };
        self.exit = Exit::Restart {
            program: update.path.clone(),
            session: self.session.id.clone(),
            input: self.editor.text().to_string(),
        };
        self.quit = true;
    }
}
