//! The history list (↑): searching, browsing, and its keys.

use super::*;

impl App {
    /// Opens the history list, searching for what is typed.
    pub(super) fn open_history(&mut self) {
        let query = self.editor.text().to_string();
        self.history = Some(HistoryView {
            items: Vec::new(),
            index: 0,
            original: query.clone(),
            query,
            mode: self.history_mode,
        });
        self.refresh_history();
    }

    /// Runs the search again (the query or mode changed) and shows the newest match.
    pub(super) fn refresh_history(&mut self) {
        let Some(view) = &mut self.history else {
            return;
        };
        view.items = search::search(
            &self.store,
            &view.query,
            view.mode,
            &self.session.id,
            self.tracker.cwd(),
            HISTORY_LIMIT,
        );
        view.index = 0;
        self.show_history_selection();
    }

    /// The input box shows the selected command in full (what was typed, when nothing matches).
    pub(super) fn show_history_selection(&mut self) {
        let Some(view) = &self.history else { return };
        let text = view
            .items
            .get(view.index)
            .map_or(view.original.clone(), |m| {
                // A command run in this session with a secret: the real one is still in memory.
                self.unredacted
                    .get(&m.entry.command)
                    .cloned()
                    .unwrap_or_else(|| m.entry.command.clone())
            });
        self.editor.set_text(&text);
    }

    pub(super) fn close_history(&mut self, restore: bool) {
        if let Some(view) = self.history.take()
            && restore
        {
            self.editor.set_text(&view.original);
        }
    }

    /// Keys while the history list is open, as in Atuin: typing filters, ↑/↓ browse, Enter runs,
    /// Tab switches mode, Esc puts back what was typed. Other keys (←/→/Home/End) close the list
    /// to edit the shown command; they return false so the input box handles them.
    pub(super) fn history_key(&mut self, key: KeyEvent) -> Result<bool> {
        let Some(view) = &mut self.history else {
            return Ok(false);
        };
        let last = view.items.len().saturating_sub(1) as isize;
        let step = |index: usize, delta: isize| (index as isize + delta).clamp(0, last) as usize;
        let Some(action) = self.keymap.action(Context::History, key) else {
            if let Some(c) = typed_char(key) {
                view.query.push(c);
                self.refresh_history();
                return Ok(true);
            }
            self.close_history(false);
            return Ok(false);
        };
        match action {
            Action::Up => view.index = step(view.index, 1),
            Action::ScrollUp => view.index = step(view.index, 10),
            Action::Down if view.index == 0 => {
                self.close_history(true);
                return Ok(true);
            }
            Action::Down => view.index = step(view.index, -1),
            Action::ScrollDown => view.index = step(view.index, -10),
            Action::Cancel => {
                self.close_history(true);
                return Ok(true);
            }
            Action::Run => {
                let command = self.editor.text().to_string();
                self.run_command(&command)?;
                return Ok(true);
            }
            Action::NextMode => {
                view.mode = view.mode.next();
                self.history_mode = view.mode;
                self.refresh_history();
                return Ok(true);
            }
            Action::DeleteBack | Action::DeleteWordBack | Action::ClearLine => {
                match action {
                    Action::DeleteBack => {
                        view.query.pop();
                    }
                    Action::DeleteWordBack => delete_last_word(&mut view.query),
                    _ => view.query.clear(),
                }
                self.refresh_history();
                return Ok(true);
            }
            _ => {
                self.close_history(false);
                return Ok(false);
            }
        }
        self.show_history_selection();
        Ok(true)
    }
}

/// Removes the last word (and the spaces after it) from a search query.
pub(super) fn delete_last_word(query: &mut String) {
    let trimmed = query.trim_end().len();
    let start = query[..trimmed].rfind(' ').map_or(0, |i| i + 1);
    query.truncate(start);
}
