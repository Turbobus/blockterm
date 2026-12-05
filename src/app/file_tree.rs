//! The folder picker (click the path above the input box, or Ctrl+O): a file tree to browse,
//! and a jump to the chosen folder without leaving a block behind.

use super::*;
use crate::file_tree::Focus;

/// Two clicks on the same row within this time are a double click.
const DOUBLE_CLICK_MS: i64 = 400;

impl App {
    pub(super) fn open_file_tree(&mut self) {
        self.close_history(false);
        self.file_tree = Some(FileTree::open(std::path::Path::new(self.tracker.cwd())));
    }

    /// Enter jumps to the chosen folder and Esc closes, wherever the focus is. Tab moves between
    /// the path field and the tree; Ctrl+H shows hidden files.
    pub(super) fn file_tree_key(&mut self, key: KeyEvent) -> Result<()> {
        let Some(tree) = &mut self.file_tree else {
            return Ok(());
        };
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc => self.file_tree = None,
            KeyCode::Enter => self.choose_folder()?,
            KeyCode::Tab | KeyCode::BackTab => {
                tree.focus = match tree.focus {
                    Focus::Tree => Focus::Field,
                    Focus::Field => Focus::Tree,
                }
            }
            KeyCode::Char('h') if ctrl => tree.show_hidden = !tree.show_hidden,
            _ => match tree.focus {
                Focus::Tree => tree_key(tree, key),
                Focus::Field => field_key(tree, key),
            },
        }
        Ok(())
    }

    pub(super) fn file_tree_button(&mut self, id: ButtonId) -> Result<()> {
        match id {
            ButtonId::TreeOk => self.choose_folder(),
            ButtonId::TreeCancel => {
                self.file_tree = None;
                Ok(())
            }
            ButtonId::Path => {
                self.open_file_tree();
                Ok(())
            }
        }
    }

    /// A click selects a row, on its arrow opens or closes the folder; a double click opens a
    /// folder or picks a file's folder. A click outside the picker closes it.
    pub(super) fn file_tree_click(&mut self, col: u16, row: u16) -> Result<()> {
        let now = now_ms();
        let Some(tree) = &mut self.file_tree else {
            return Ok(());
        };
        let field = self.layout.tree_field;
        if contains(field, col, row) {
            tree.focus = Focus::Field;
            let offset = self.layout.tree_field_scroll;
            tree.field
                .click(usize::MAX, 0, (col - field.x) as usize + offset, false);
            return Ok(());
        }
        let Some(hit) = self.layout.tree_rows.iter().find(|r| r.row == row) else {
            if !contains(self.layout.tree, col, row) {
                self.file_tree = None;
            }
            return Ok(());
        };
        tree.focus = Focus::Tree;
        let double = self.last_click.is_some_and(|(id, at)| {
            id == hit.id && now - at < DOUBLE_CLICK_MS && tree.selected() == hit.id
        });
        self.last_click = Some((hit.id, now));
        if col == hit.arrow_col {
            tree.toggle(hit.id);
        } else if double {
            self.last_click = None;
            if hit.is_dir {
                tree.toggle(hit.id);
            } else {
                tree.select(hit.id);
                return self.choose_folder();
            }
        } else {
            tree.select(hit.id);
        }
        Ok(())
    }

    pub(super) fn file_tree_scroll(&mut self, rows: isize) {
        if let Some(tree) = &mut self.file_tree {
            tree.scroll = tree.scroll.saturating_add_signed(rows);
            tree.follow_selection = false;
        }
    }

    fn choose_folder(&mut self) -> Result<()> {
        match self.file_tree.as_ref().and_then(FileTree::target) {
            Some(dir) => self.jump_to(&dir),
            None => Ok(()),
        }
    }

    /// Changes the shell's folder without leaving a block behind (unless `cd` fails).
    pub(super) fn jump_to(&mut self, dir: &std::path::Path) -> Result<()> {
        self.file_tree = None;
        if self.tracker.state() != ShellState::Ready {
            return Ok(());
        }
        let command = self.shell.kind().cd_command(dir);
        self.quiet_command = Some(command.clone());
        self.tracker.expect_command(command.clone());
        let mut bytes = keys::encode_paste(&command, self.emu.mode());
        bytes.push(b'\r');
        self.shell.write(&bytes)
    }
}

/// ↑/↓ choose, →/← open and close (or step in and out), Space opens or closes, letters jump to
/// a name.
fn tree_key(tree: &mut FileTree, key: KeyEvent) {
    match key.code {
        KeyCode::Up => tree.move_by(-1),
        KeyCode::Down => tree.move_by(1),
        KeyCode::PageUp => tree.move_by(-10),
        KeyCode::PageDown => tree.move_by(10),
        KeyCode::Home => tree.move_by(isize::MIN / 2),
        KeyCode::End => tree.move_by(isize::MAX / 2),
        KeyCode::Right => tree.right(),
        KeyCode::Left | KeyCode::Backspace => tree.left(),
        KeyCode::Char(' ') => tree.toggle(tree.selected()),
        KeyCode::Char(c)
            if !key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
        {
            tree.find(c, now_ms())
        }
        _ => {}
    }
}

/// The path field edits like the input box; ↑/↓ go back to the tree.
fn field_key(tree: &mut FileTree, key: KeyEvent) {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);
    let field = &mut tree.field;
    let before = field.text().to_string();
    match key.code {
        KeyCode::Up | KeyCode::Down => {
            tree.focus = Focus::Tree;
            tree_key(tree, key);
            return;
        }
        KeyCode::Char(c) if ctrl => match c.to_ascii_lowercase() {
            'a' => field.select_all(),
            'w' => field.delete_word_back(),
            'u' => field.set_text(""),
            'z' if shift => field.redo(),
            'z' | '_' | '7' | '/' => field.undo(),
            _ => {}
        },
        KeyCode::Char(c) => field.insert(&c.to_string()),
        KeyCode::Backspace if ctrl => field.delete_word_back(),
        KeyCode::Backspace => field.backspace(),
        KeyCode::Delete => field.delete(),
        KeyCode::Left if ctrl => field.word_left(shift),
        KeyCode::Right if ctrl => field.word_right(shift),
        KeyCode::Left => field.move_left(shift),
        KeyCode::Right => field.move_right(shift),
        KeyCode::Home => field.line_start(shift),
        KeyCode::End => field.line_end(shift),
        _ => {}
    }
    if tree.field.text() != before {
        tree.field_changed();
    }
}
