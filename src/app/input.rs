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
        if self.passthrough() {
            if !self.emu.alt_screen() && self.scroll_key(key) {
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
        if key.code == KeyCode::Char('o') && key.modifiers.contains(KeyModifiers::CONTROL) {
            self.open_file_tree();
            return Ok(());
        }
        if self.history.is_some() && self.history_key(key)? {
            return Ok(());
        }
        if self.scroll_key(key) || self.block_key(key)? {
            return Ok(());
        }
        self.completions.clear();
        self.editor_key(key)
    }

    /// Shift+PageUp/PageDown (and PageUp/PageDown in the input box) scroll the blocks.
    pub(super) fn scroll_key(&mut self, key: KeyEvent) -> bool {
        let page = self.layout.blocks.height.max(1) as usize;
        let shifted = key.modifiers.contains(KeyModifiers::SHIFT);
        match key.code {
            KeyCode::PageUp if shifted || !self.passthrough() => {
                self.scroll += page.saturating_sub(2).max(1)
            }
            KeyCode::PageDown if shifted || !self.passthrough() => {
                self.scroll = self.scroll.saturating_sub(page.saturating_sub(2).max(1))
            }
            _ => return false,
        }
        true
    }

    /// With a block selected (by clicking it): Alt+C copies its output, Alt+Shift+C its command,
    /// Alt+R reruns it, Alt+E puts the command in the input box, Esc deselects.
    pub(super) fn block_key(&mut self, key: KeyEvent) -> Result<bool> {
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        match key.code {
            KeyCode::Esc if self.selected.is_some() => self.selected = None,
            KeyCode::Char('c') if alt && self.selected.is_some() => self.copy_selected(false),
            KeyCode::Char('C') if alt && self.selected.is_some() => self.copy_selected(true),
            KeyCode::Char('r') if alt && self.selected.is_some() => {
                let command = self.blocks[self.selected.unwrap()].command.clone();
                self.run_command(&command)?;
            }
            KeyCode::Char('e') if alt && self.selected.is_some() => {
                let command = self.blocks[self.selected.unwrap()].command.clone();
                self.editor.set_text(&command);
                self.selected = None;
            }
            _ => return Ok(false),
        }
        Ok(true)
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
        self.clipboard.copy(&text);
        self.notify(if command {
            "Copied command"
        } else {
            "Copied output"
        });
    }

    pub(super) fn editor_key(&mut self, key: KeyEvent) -> Result<()> {
        let m = key.modifiers;
        let ctrl = m.contains(KeyModifiers::CONTROL);
        let shift = m.contains(KeyModifiers::SHIFT);
        let alt = m.contains(KeyModifiers::ALT);
        let width = self.layout.input_text.width.max(1) as usize;
        match key.code {
            KeyCode::Enter if shift || alt => self.editor.insert("\n"),
            // Emacs keys, which some terminals send for Ctrl+←/→ (Herdr does).
            KeyCode::Char('b') if alt && !ctrl => self.editor.word_left(shift),
            KeyCode::Char('f') if alt && !ctrl && !shift && self.accept_suggestion(true) => {}
            KeyCode::Char('f') if alt && !ctrl => self.editor.word_right(shift),
            KeyCode::Char('B') if alt && !ctrl => self.editor.word_left(true),
            KeyCode::Char('F') if alt && !ctrl => self.editor.word_right(true),
            KeyCode::Char('d') if alt && !ctrl => self.editor.delete_word_forward(),
            KeyCode::Enter => {
                let command = self.editor.text().trim_end_matches('\n').to_string();
                self.run_command(&command)?;
            }
            KeyCode::Char(c) if ctrl => match c.to_ascii_lowercase() {
                'a' => self.editor.select_all(),
                'c' => match self.editor.selected_text() {
                    Some(text) => {
                        let text = text.to_string();
                        self.clipboard.copy(&text);
                        self.editor.clear_selection();
                        self.notify("Copied");
                    }
                    None => self.editor.reset(),
                },
                'x' => {
                    if let Some(text) = self.editor.cut() {
                        self.clipboard.copy(&text);
                    }
                }
                'v' => {
                    if let Some(text) = self.clipboard.paste() {
                        self.editor.insert(&text);
                    }
                }
                'z' if shift => self.editor.redo(),
                // Ctrl+_ (sent as Ctrl+7 or Ctrl+/) is undo in emacs and zsh; Herdr sends it for Ctrl+Z.
                'z' | '_' | '7' | '/' => self.editor.undo(),
                'y' => self.editor.redo(),
                'w' | 'h' => self.editor.delete_word_back(),
                'u' => self.editor.reset(),
                'l' => self.clear_blocks()?,
                // Twice within two seconds to leave, as in Claude Code.
                'd' if self.editor.is_empty() => {
                    if self.exit_armed_until > now_ms() {
                        self.shell.write(&[0x04])?;
                    } else {
                        self.exit_armed_until = now_ms() + 2000;
                        self.notice =
                            Some(("Press Ctrl+D again to exit".into(), self.exit_armed_until));
                    }
                }
                _ => {}
            },
            KeyCode::Char(c) => self.editor.insert(&c.to_string()),
            KeyCode::Backspace if ctrl || alt => self.editor.delete_word_back(),
            KeyCode::Backspace => self.editor.backspace(),
            KeyCode::Delete if ctrl => self.editor.delete_word_forward(),
            KeyCode::Delete => self.editor.delete(),
            KeyCode::Left if ctrl => self.editor.word_left(shift),
            KeyCode::Right if ctrl && !shift && self.accept_suggestion(true) => {}
            KeyCode::Right if ctrl => self.editor.word_right(shift),
            KeyCode::Left => self.editor.move_left(shift),
            KeyCode::Right | KeyCode::End if !shift && self.accept_suggestion(false) => {}
            KeyCode::Right => self.editor.move_right(shift),
            KeyCode::Home => self.editor.line_start(shift),
            KeyCode::End => self.editor.line_end(shift),
            KeyCode::Up => {
                // ↑ on the first row opens history; otherwise it moves the cursor up a row.
                let moved = (shift || !self.editor.on_first_row(width))
                    && self.editor.move_up(width, shift);
                if !moved && !shift {
                    self.open_history();
                }
            }
            KeyCode::Down => {
                self.editor.move_down(width, shift);
            }
            KeyCode::Tab => self.complete(),
            KeyCode::Esc => self.editor.clear_selection(),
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
            Outcome::Clicked(id) => return self.file_tree_button(id),
            Outcome::Handled => return Ok(()),
            Outcome::Ignored => {}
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
                    let hit = self
                        .layout
                        .block_rows
                        .get((row - self.layout.blocks.y) as usize)
                        .copied()
                        .flatten();
                    self.selected = if hit == self.selected { None } else { hit };
                }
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
            MouseEventKind::Up(MouseButton::Left) => self.selecting_input = false,
            _ => {}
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
