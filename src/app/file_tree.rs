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

    /// Run (Enter) changes to the chosen folder and Cancel (Esc) closes, wherever the focus is;
    /// switch-focus (Tab) moves between the path field and the tree.
    pub(super) fn file_tree_key(&mut self, key: KeyEvent) -> Result<()> {
        let Some(tree) = &mut self.file_tree else {
            return Ok(());
        };
        let context = match tree.focus {
            Focus::Tree => Context::Folders,
            Focus::Field => Context::Path,
        };
        match self.keymap.action(context, key) {
            Some(Action::Cancel) => self.file_tree = None,
            Some(Action::Run) => self.choose_folder()?,
            Some(Action::SwitchFocus) => {
                tree.focus = match tree.focus {
                    Focus::Tree => Focus::Field,
                    Focus::Field => Focus::Tree,
                }
            }
            Some(Action::ToggleHidden) => tree.show_hidden = !tree.show_hidden,
            action => match tree.focus {
                Focus::Tree => tree_key(tree, action, typed_char(key)),
                Focus::Field => field_key(tree, action, typed_char(key)),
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

/// The tree: ↑/↓ choose, →/← open and close (or step in and out), Space opens or closes,
/// letters jump to a name.
fn tree_key(tree: &mut FileTree, action: Option<Action>, typed: Option<char>) {
    match action {
        Some(Action::Up) => tree.move_by(-1),
        Some(Action::Down) => tree.move_by(1),
        Some(Action::ScrollUp) => tree.move_by(-10),
        Some(Action::ScrollDown) => tree.move_by(10),
        Some(Action::LineStart) => tree.move_by(isize::MIN / 2),
        Some(Action::LineEnd) => tree.move_by(isize::MAX / 2),
        Some(Action::Open) => tree.right(),
        Some(Action::Close) => tree.left(),
        Some(Action::Toggle) => tree.toggle(tree.selected()),
        None => {
            if let Some(c) = typed {
                tree.find(c, now_ms());
            }
        }
        _ => {}
    }
}

/// The path field edits like the input box; ↑/↓ go back to the tree.
fn field_key(tree: &mut FileTree, action: Option<Action>, typed: Option<char>) {
    let field = &mut tree.field;
    let before = field.text().to_string();
    match action {
        Some(Action::Up | Action::Down) => {
            tree.focus = Focus::Tree;
            tree_key(tree, action, None);
            return;
        }
        Some(Action::Left) => field.move_left(false),
        Some(Action::Right) => field.move_right(false),
        Some(Action::WordLeft) => field.word_left(false),
        Some(Action::WordRight) => field.word_right(false),
        Some(Action::LineStart) => field.line_start(false),
        Some(Action::LineEnd) => field.line_end(false),
        Some(Action::SelectLeft) => field.move_left(true),
        Some(Action::SelectRight) => field.move_right(true),
        Some(Action::SelectWordLeft) => field.word_left(true),
        Some(Action::SelectWordRight) => field.word_right(true),
        Some(Action::SelectLineStart) => field.line_start(true),
        Some(Action::SelectLineEnd) => field.line_end(true),
        Some(Action::SelectAll) => field.select_all(),
        Some(Action::Undo) => field.undo(),
        Some(Action::Redo) => field.redo(),
        Some(Action::DeleteBack) => field.backspace(),
        Some(Action::DeleteForward) => field.delete(),
        Some(Action::DeleteWordBack) => field.delete_word_back(),
        Some(Action::ClearLine) => field.set_text(""),
        None => {
            if let Some(c) = typed {
                field.insert(&c.to_string());
            }
        }
        _ => {}
    }
    if tree.field.text() != before {
        tree.field_changed();
    }
}
