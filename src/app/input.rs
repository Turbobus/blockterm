//! Keys, mouse and paste: what the input box, the block list and running programs get.

use super::*;

impl App {
    pub(super) fn on_input(&mut self, input: InputEvent) -> Result<()> {
        match input {
            InputEvent::Key(key) if key.kind != KeyEventKind::Release => self.on_key(key)?,
            InputEvent::Mouse(mouse) => self.on_mouse(mouse)?,
            InputEvent::Paste(text) => self.on_paste(&text)?,
            InputEvent::Resize(columns, lines) => self.resize(columns, lines)?,
            _ => {}
        }
        Ok(())
    }

    pub(super) fn on_key(&mut self, key: KeyEvent) -> Result<()> {
        // Text selected in the blocks is copied with the copy key, even while a command runs
        // (it would interrupt it otherwise).
        if self.text_selection.is_some()
            && self.keymap.action(Context::Input, key) == Some(Action::Copy)
        {
            self.copy_text_selection();
            return Ok(());
        }
        if self.passthrough() {
            if !self.emu.alt_screen() && self.passthrough_scroll(key) {
                return Ok(());
            }
            let bytes = keys::encode_key(key, self.emu.mode());
            if !bytes.is_empty() {
                self.scroll = 0;
                self.shell.write(&bytes)?;
            }
            return Ok(());
        }
        if self.file_tree.is_some() {
            return self.file_tree_key(key);
        }
        if self.history.is_some() && self.history_key(key)? {
            return Ok(());
        }
        if self.selected.is_some()
            && let Some(action) = self.keymap.action(Context::Block, key)
        {
            return self.block_action(action);
        }
        self.completions.clear();
        match self.keymap.action(Context::Input, key) {
            Some(action) => self.input_action(action),
            None => {
                if let Some(c) = typed_char(key) {
                    self.editor.insert(&c.to_string());
                }
                Ok(())
            }
        }
    }

    /// While a command runs, Shift+PageUp/PageDown scroll the blocks (other keys go to it).
    fn passthrough_scroll(&mut self, key: KeyEvent) -> bool {
        if !key.modifiers.contains(KeyModifiers::SHIFT) {
            return false;
        }
        match key.code {
            KeyCode::PageUp => self.scroll_page(1),
            KeyCode::PageDown => self.scroll_page(-1),
            _ => return false,
        }
        true
    }

    fn scroll_page(&mut self, direction: isize) {
        let page = (self.layout.blocks.height as usize)
            .saturating_sub(2)
            .max(1);
        self.scroll = if direction > 0 {
            self.scroll + page
        } else {
            self.scroll.saturating_sub(page)
        };
    }

    /// Keys for the selected block (clicked): copy, rerun, edit, deselect.
    fn block_action(&mut self, action: Action) -> Result<()> {
        let Some(index) = self.selected else {
            return Ok(());
        };
        match action {
            Action::CopyOutput => self.copy_selected(false),
            Action::CopyCommand => self.copy_selected(true),
            Action::Rerun => {
                let command = self.blocks[index].command.clone();
                self.run_command(&command)?;
            }
            Action::Edit => {
                let command = self.blocks[index].command.clone();
                self.editor.set_text(&command);
                self.selected = None;
            }
            Action::Cancel => self.selected = None,
            _ => {}
        }
        Ok(())
    }

    pub(super) fn copy_selected(&mut self, command: bool) {
        let Some(block) = self.selected.and_then(|i| self.blocks.get(i)) else {
            return;
        };
        let text = if command {
            block.command.clone()
        } else {
            plain_text(&block.output)
        };
        self.copy(&text, Some(if command { "command" } else { "output" }));
    }

    fn input_action(&mut self, action: Action) -> Result<()> {
        let width = self.layout.input_text.width.max(1) as usize;
        // At the end of the text, moving right takes the grey suggestion.
        let suggestion_taken = match action {
            Action::Right | Action::LineEnd => self.accept_suggestion(false),
            Action::WordRight => self.accept_suggestion(true),
            _ => false,
        };
        if suggestion_taken {
            return Ok(());
        }
        let editor = &mut self.editor;
        match action {
            Action::Run => {
                let command = editor.text().trim_end_matches('\n').to_string();
                self.run_command(&command)?;
            }
            Action::Newline => editor.insert("\n"),
            Action::Complete => self.complete(),
            Action::Left => editor.move_left(false),
            Action::Right => editor.move_right(false),
            Action::Up => {
                // On the first row it opens history; otherwise it moves the cursor up a row.
                let moved = !editor.on_first_row(width) && editor.move_up(width, false);
                if !moved {
                    self.open_history();
                }
            }
            Action::Down => {
                editor.move_down(width, false);
            }
            Action::WordLeft => editor.word_left(false),
            Action::WordRight => editor.word_right(false),
            Action::LineStart => editor.line_start(false),
            Action::LineEnd => editor.line_end(false),
            Action::SelectLeft => editor.move_left(true),
            Action::SelectRight => editor.move_right(true),
            Action::SelectUp => {
                editor.move_up(width, true);
            }
            Action::SelectDown => {
                editor.move_down(width, true);
            }
            Action::SelectWordLeft => editor.word_left(true),
            Action::SelectWordRight => editor.word_right(true),
            Action::SelectLineStart => editor.line_start(true),
            Action::SelectLineEnd => editor.line_end(true),
            Action::SelectAll => editor.select_all(),
            Action::Copy => match editor.selected_text() {
                Some(text) => {
                    let text = text.to_string();
                    self.copy(&text, None);
                    self.editor.clear_selection();
                }
                None => editor.reset(),
            },
            Action::Cut => {
                if let Some(text) = editor.cut() {
                    self.clipboard.copy(&text);
                }
            }
            Action::Paste => {
                if let Some(text) = self.clipboard.paste() {
                    self.editor.insert(&text);
                }
            }
            Action::Undo => editor.undo(),
            Action::Redo => editor.redo(),
            Action::DeleteBack => editor.backspace(),
            Action::DeleteForward => editor.delete(),
            Action::DeleteWordBack => editor.delete_word_back(),
            Action::DeleteWordForward => editor.delete_word_forward(),
            Action::ClearLine => editor.reset(),
            Action::ClearBlocks => self.clear_blocks()?,
            // Twice within two seconds to leave, as in Claude Code.
            Action::Exit if editor.is_empty() => {
                if self.exit_armed_until > now_ms() {
                    self.shell.write(&[0x04])?;
                } else {
                    self.exit_armed_until = now_ms() + 2000;
                    self.notice = Some(Notice {
                        text: "Press Ctrl+D again to exit".into(),
                        until: self.exit_armed_until,
                        done: false,
                    });
                }
            }
            Action::Folders => self.open_file_tree(),
            Action::ScrollUp => self.scroll_page(1),
            Action::ScrollDown => self.scroll_page(-1),
            Action::Cancel => {
                editor.clear_selection();
                self.text_selection = None;
            }
            _ => {}
        }
        Ok(())
    }

    /// The greyed rest of a history command after the cursor, when it is at the end of the text.
    pub(crate) fn suggestion(&self) -> Option<&str> {
        if self.passthrough() || self.history.is_some() || !self.editor.at_end() {
            return None;
        }
        self.suggester.suggest(self.editor.text())
    }

    /// →/End take the whole suggestion, Ctrl+→/Alt+F its next word. False when there is none.
    fn accept_suggestion(&mut self, one_word: bool) -> bool {
        let Some(rest) = self.suggestion() else {
            return false;
        };
        let rest = if one_word {
            suggest::first_word(rest)
        } else {
            rest
        }
        .to_string();
        self.editor.insert(&rest);
        true
    }

    pub(super) fn complete(&mut self) {
        let before = &self.editor.text()[..self.editor.cursor()];
        let shell = self.shell.kind();
        match complete::complete_path(before, self.tracker.cwd(), |w| shell.escape_word(w)) {
            Some(c) => {
                if !c.insert.is_empty() {
                    self.editor.insert(&c.insert);
                }
                self.completions = c.candidates;
            }
            None => self.completions.clear(),
        }
    }

    pub(super) fn run_command(&mut self, command: &str) -> Result<()> {
        if command.trim().is_empty() {
            return Ok(());
        }
        self.history = None;
        self.selected = None;
        self.scroll = 0;
        self.editor.reset();
        if command.trim() == "clear" {
            return self.clear_blocks();
        }
        self.tracker.expect_command(command.to_string());
        let mut bytes = keys::encode_paste(command, self.emu.mode());
        bytes.push(b'\r');
        self.shell.write(&bytes)
    }

    /// `clear` and Ctrl+L: an empty screen, and the session's saved blocks go too.
    pub(super) fn clear_blocks(&mut self) -> Result<()> {
        self.store.clear_blocks(&self.session.id)?;
        self.blocks.clear();
        self.restored_count = 0;
        self.selected = None;
        self.text_selection = None;
        self.drag = None;
        self.last_press = None;
        self.scroll = 0;
        self.cache.clear();
        Ok(())
    }

    pub(super) fn on_mouse(&mut self, mouse: MouseEvent) -> Result<()> {
        if self.emu.alt_screen() {
            if let Some(bytes) = keys::encode_mouse(mouse, self.emu.mode()) {
                self.shell.write(&bytes)?;
            } else if matches!(
                mouse.kind,
                MouseEventKind::ScrollUp | MouseEventKind::ScrollDown
            ) {
                // Programs without mouse support (less, man) scroll with arrow keys.
                let code = if mouse.kind == MouseEventKind::ScrollUp {
                    KeyCode::Up
                } else {
                    KeyCode::Down
                };
                let key = KeyEvent::new(code, KeyModifiers::NONE);
                for _ in 0..3 {
                    self.shell.write(&keys::encode_key(key, self.emu.mode()))?;
                }
            }
            return Ok(());
        }
        let (col, row) = (mouse.column, mouse.row);
        match self.pointer.on_mouse(mouse) {
            Outcome::Clicked(id) => return self.on_button(id),
            Outcome::Handled => return Ok(()),
            Outcome::Ignored => {}
        }
        // A press in the blocks decides itself (Shift+click extends the selection).
        if mouse.kind == MouseEventKind::Down(MouseButton::Left)
            && !contains(self.layout.blocks, col, row)
        {
            self.text_selection = None;
        }
        match mouse.kind {
            MouseEventKind::ScrollUp if self.file_tree.is_some() => self.file_tree_scroll(-3),
            MouseEventKind::ScrollDown if self.file_tree.is_some() => self.file_tree_scroll(3),
            MouseEventKind::ScrollUp => self.scroll += 3,
            MouseEventKind::ScrollDown => self.scroll = self.scroll.saturating_sub(3),
            MouseEventKind::Down(MouseButton::Left) if self.file_tree.is_some() => {
                self.file_tree_click(col, row)?
            }
            MouseEventKind::Down(MouseButton::Left) => {
                if let Some(&(_, index)) = self.layout.history_rows.iter().find(|(r, _)| *r == row)
                {
                    if let Some(view) = &mut self.history {
                        view.index = index;
                    }
                    self.show_history_selection();
                } else if contains(self.layout.input_text, col, row) && !self.passthrough() {
                    let r = self.layout.input_text;
                    let shift = mouse.modifiers.contains(KeyModifiers::SHIFT);
                    self.editor.click(
                        r.width as usize,
                        (row - r.y) as usize,
                        (col - r.x) as usize,
                        shift,
                    );
                    self.close_history(false);
                    self.selecting_input = true;
                } else if contains(self.layout.blocks, col, row) {
                    let shift = mouse.modifiers.contains(KeyModifiers::SHIFT);
                    self.press_in_blocks(col, row, shift);
                }
            }
            MouseEventKind::Drag(MouseButton::Left) if self.drag.is_some() => {
                self.drag_in_blocks(col, row)
            }
            MouseEventKind::Drag(MouseButton::Left) if self.selecting_input => {
                let r = self.layout.input_text;
                let row = row.clamp(r.y, r.y + r.height.saturating_sub(1));
                let col = col.clamp(r.x, r.x + r.width);
                self.editor.click(
                    r.width as usize,
                    (row - r.y) as usize,
                    (col - r.x) as usize,
                    true,
                );
            }
            MouseEventKind::Up(MouseButton::Left) => {
                self.selecting_input = false;
                self.release_in_blocks();
            }
            _ => {}
        }
        Ok(())
    }

    fn on_button(&mut self, id: ButtonId) -> Result<()> {
        match id {
            ButtonId::Path => self.open_file_tree(),
            ButtonId::TreeOk => self.choose_folder()?,
            ButtonId::TreeCancel => self.file_tree = None,
            ButtonId::Restart => self.request_restart(),
        }
        Ok(())
    }

    pub(super) fn on_paste(&mut self, text: &str) -> Result<()> {
        if self.passthrough() {
            self.shell
                .write(&keys::encode_paste(text, self.emu.mode()))?;
        } else if let Some(tree) = &mut self.file_tree {
            tree.focus = crate::file_tree::Focus::Field;
            tree.field.insert(text.lines().next().unwrap_or_default());
            tree.field_changed();
        } else if let Some(view) = &mut self.history {
            view.query.push_str(text.lines().next().unwrap_or_default());
            self.refresh_history();
        } else {
            self.editor.insert(&text.replace("\r\n", "\n"));
        }
        Ok(())
    }
}
