//! The input box's text: cursor, selection, undo/redo and line wrapping. All positions are
//! byte offsets on grapheme boundaries; nothing here knows about keys or drawing.

use std::time::Instant;

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// Undo steps, as in VS Code: one Ctrl+Z takes back a word (a space or new line starts the
/// next step), and a pause this long between keys also starts one (CodeMirror's default).
const UNDO_PAUSE_MS: u128 = 500;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Snapshot {
    text: String,
    cursor: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EditKind {
    /// Single characters typed, spaces and new lines included.
    Typing,
    /// Single characters removed with Backspace or Delete.
    Deleting,
    /// Pastes, cuts, word deletes, replacing the text: always their own step.
    Other,
}

#[derive(Clone, Debug, Default)]
pub struct Editor {
    text: String,
    cursor: usize,
    /// The other end of the selection, when there is one.
    anchor: Option<usize>,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    /// The kind and time of the last edit, while edits can still join its undo step.
    last_edit: Option<LastEdit>,
    /// Milliseconds to use as "now" in tests.
    #[cfg(test)]
    fake_now: Option<u128>,
}

#[derive(Clone, Copy, Debug)]
struct LastEdit {
    kind: EditKind,
    /// When it happened (ms).
    at: u128,
}

/// One drawn row: a byte range of the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    pub start: usize,
    pub end: usize,
}

impl Editor {
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// The cursor is after the last character and nothing is selected (where suggestions show).
    pub fn at_end(&self) -> bool {
        self.cursor == self.text.len() && self.selection().is_none()
    }

    /// Replaces everything (history browsing, restoring); undoable as one step.
    pub fn set_text(&mut self, text: &str) {
        self.checkpoint(EditKind::Other, false);
        self.text = text.to_string();
        self.cursor = self.text.len();
        self.anchor = None;
    }

    /// Empties the box without an undo step (after running a command).
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn selection(&self) -> Option<(usize, usize)> {
        let anchor = self.anchor?;
        (anchor != self.cursor).then(|| (anchor.min(self.cursor), anchor.max(self.cursor)))
    }

    pub fn selected_text(&self) -> Option<&str> {
        self.selection().map(|(a, b)| &self.text[a..b])
    }

    pub fn clear_selection(&mut self) {
        self.anchor = None;
    }

    pub fn select_all(&mut self) {
        self.anchor = Some(0);
        self.cursor = self.text.len();
    }

    /// Types or pastes text over the selection.
    pub fn insert(&mut self, s: &str) {
        let kind = if s.chars().count() == 1 && self.selection().is_none() {
            EditKind::Typing
        } else {
            EditKind::Other
        };
        let after_word = self.text[..self.cursor]
            .chars()
            .next_back()
            .is_some_and(|c| !c.is_whitespace());
        self.checkpoint(kind, after_word && s.chars().all(char::is_whitespace));
        self.delete_selection();
        self.text.insert_str(self.cursor, s);
        self.cursor += s.len();
    }

    pub fn backspace(&mut self) {
        if self.selection().is_some() {
            self.checkpoint(EditKind::Other, false);
            self.delete_selection();
        } else if self.cursor > 0 {
            let prev = self.prev_boundary(self.cursor);
            let space = self.text[prev..self.cursor]
                .chars()
                .all(char::is_whitespace);
            self.checkpoint(EditKind::Deleting, space);
            self.text.replace_range(prev..self.cursor, "");
            self.cursor = prev;
        }
    }

    pub fn delete(&mut self) {
        if self.selection().is_some() {
            self.checkpoint(EditKind::Other, false);
            self.delete_selection();
        } else if self.cursor < self.text.len() {
            let next = self.next_boundary(self.cursor);
            let space = self.text[self.cursor..next]
                .chars()
                .all(char::is_whitespace);
            self.checkpoint(EditKind::Deleting, space);
            self.text.replace_range(self.cursor..next, "");
        }
    }

    pub fn delete_word_back(&mut self) {
        if self.selection().is_none() {
            self.anchor = Some(self.cursor);
            self.cursor = self.word_left_of(self.cursor);
        }
        self.backspace();
    }

    pub fn delete_word_forward(&mut self) {
        if self.selection().is_none() {
            self.anchor = Some(self.cursor);
            self.cursor = self.word_right_of(self.cursor);
        }
        self.delete();
    }

    /// Removes and returns the selection (Ctrl+X).
    pub fn cut(&mut self) -> Option<String> {
        let text = self.selected_text()?.to_string();
        self.checkpoint(EditKind::Other, false);
        self.delete_selection();
        Some(text)
    }

    pub fn undo(&mut self) {
        if let Some(prev) = self.undo.pop() {
            self.redo.push(self.snapshot());
            self.restore(prev);
        }
    }

    pub fn redo(&mut self) {
        if let Some(next) = self.redo.pop() {
            self.undo.push(self.snapshot());
            self.restore(next);
        }
    }

    pub fn move_left(&mut self, select: bool) {
        if !select && let Some((a, _)) = self.selection() {
            self.cursor = a;
            self.anchor = None;
            return;
        }
        let to = self.prev_boundary(self.cursor);
        self.move_to(to, select);
    }

    pub fn move_right(&mut self, select: bool) {
        if !select && let Some((_, b)) = self.selection() {
            self.cursor = b;
            self.anchor = None;
            return;
        }
        let to = self.next_boundary(self.cursor);
        self.move_to(to, select);
    }

    pub fn word_left(&mut self, select: bool) {
        let to = self.word_left_of(self.cursor);
        self.move_to(to, select);
    }

    pub fn word_right(&mut self, select: bool) {
        let to = self.word_right_of(self.cursor);
        self.move_to(to, select);
    }

    pub fn line_start(&mut self, select: bool) {
        let to = self.text[..self.cursor].rfind('\n').map_or(0, |i| i + 1);
        self.move_to(to, select);
    }

    pub fn line_end(&mut self, select: bool) {
        let to = self.text[self.cursor..]
            .find('\n')
            .map_or(self.text.len(), |i| self.cursor + i);
        self.move_to(to, select);
    }

    /// Moves up one drawn row; false when already on the first row (the caller opens history).
    pub fn move_up(&mut self, width: usize, select: bool) -> bool {
        self.move_rows(width, -1, select)
    }

    pub fn move_down(&mut self, width: usize, select: bool) -> bool {
        self.move_rows(width, 1, select)
    }

    pub fn on_first_row(&self, width: usize) -> bool {
        self.cursor_position(width).0 == 0
    }

    /// Places the cursor at a drawn position (a mouse click).
    pub fn click(&mut self, width: usize, row: usize, col: usize, select: bool) {
        let to = self.index_at(width, row, col);
        self.move_to(to, select);
    }

    /// Splits the text into drawn rows: at newlines, and where a row would exceed `width`.
    pub fn rows(&self, width: usize) -> Vec<Row> {
        let width = width.max(1);
        let mut rows = Vec::new();
        let mut line_start = 0;
        for line in self.text.split('\n') {
            let mut start = line_start;
            let mut used = 0;
            for (i, g) in line.grapheme_indices(true) {
                let w = g.width();
                if used + w > width && used > 0 {
                    rows.push(Row {
                        start,
                        end: line_start + i,
                    });
                    start = line_start + i;
                    used = 0;
                }
                used += w;
            }
            rows.push(Row {
                start,
                end: line_start + line.len(),
            });
            line_start += line.len() + 1;
        }
        rows
    }

    /// The cursor's drawn (row, column).
    pub fn cursor_position(&self, width: usize) -> (usize, usize) {
        let rows = self.rows(width);
        let index = rows
            .iter()
            .rposition(|r| r.start <= self.cursor && self.cursor <= r.end)
            .unwrap_or(rows.len() - 1);
        let row = rows[index];
        // At a wrap point the cursor belongs to the start of the next row.
        let index =
            if self.cursor == row.end && index + 1 < rows.len() && rows[index + 1].start == row.end
            {
                index + 1
            } else {
                index
            };
        let row = rows[index];
        (index, self.text[row.start..self.cursor].width())
    }

    fn index_at(&self, width: usize, row: usize, col: usize) -> usize {
        let rows = self.rows(width);
        let Some(r) = rows.get(row.min(rows.len() - 1)) else {
            return self.text.len();
        };
        let mut used = 0;
        for (i, g) in self.text[r.start..r.end].grapheme_indices(true) {
            let w = g.width();
            if used + w > col {
                return r.start + i;
            }
            used += w;
        }
        r.end
    }

    fn move_rows(&mut self, width: usize, delta: isize, select: bool) -> bool {
        let (row, col) = self.cursor_position(width);
        let rows = self.rows(width).len();
        let target = row as isize + delta;
        if target < 0 || target >= rows as isize {
            return false;
        }
        let to = self.index_at(width, target as usize, col);
        self.move_to(to, select);
        true
    }

    fn move_to(&mut self, to: usize, select: bool) {
        if select {
            self.anchor.get_or_insert(self.cursor);
        } else {
            self.anchor = None;
        }
        self.cursor = to;
        self.last_edit = None;
    }

    fn delete_selection(&mut self) {
        if let Some((a, b)) = self.selection() {
            self.text.replace_range(a..b, "");
            self.cursor = a;
        }
        self.anchor = None;
    }

    /// Saves an undo step before an edit, unless the edit continues the current burst: the same
    /// kind of typing or deleting, no cursor move in between, and no pause.
    /// Saves an undo step before an edit, unless the edit continues the current word (see
    /// [`UNDO_PAUSE_MS`]). `boundary`: the edit starts a new word (whitespace after a word).
    fn checkpoint(&mut self, kind: EditKind, boundary: bool) {
        let now = self.now();
        let continues = matches!(self.last_edit, Some(last)
            if last.kind == kind && kind != EditKind::Other && !boundary
                && now.saturating_sub(last.at) < UNDO_PAUSE_MS);
        if !continues {
            self.undo.push(self.snapshot());
            if self.undo.len() > 200 {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.last_edit = Some(LastEdit { kind, at: now });
    }

    fn now(&self) -> u128 {
        #[cfg(test)]
        if let Some(t) = self.fake_now {
            return t;
        }
        static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        START.get_or_init(Instant::now).elapsed().as_millis()
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            text: self.text.clone(),
            cursor: self.cursor,
        }
    }

    fn restore(&mut self, s: Snapshot) {
        self.text = s.text;
        self.cursor = s.cursor.min(self.text.len());
        self.anchor = None;
        self.last_edit = None;
    }

    fn prev_boundary(&self, i: usize) -> usize {
        self.text[..i]
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |(j, _)| j)
    }

    fn next_boundary(&self, i: usize) -> usize {
        self.text[i..]
            .graphemes(true)
            .next()
            .map_or(i, |g| i + g.len())
    }

    fn word_left_of(&self, i: usize) -> usize {
        let before = &self.text[..i];
        let trimmed = before.trim_end_matches(|c: char| c.is_whitespace());
        trimmed
            .rfind(|c: char| c.is_whitespace() || is_separator(c))
            .map_or(0, |j| {
                let c = trimmed[j..].chars().next().unwrap();
                j + c.len_utf8()
            })
    }

    fn word_right_of(&self, i: usize) -> usize {
        let after = &self.text[i..];
        let skip = after.len() - after.trim_start_matches(|c: char| c.is_whitespace()).len();
        let rest = &after[skip..];
        let word = rest
            .find(|c: char| c.is_whitespace() || is_separator(c))
            .unwrap_or(rest.len());
        let word = if word == 0 {
            rest.chars().next().map_or(0, char::len_utf8)
        } else {
            word
        };
        i + skip + word
    }
}

fn is_separator(c: char) -> bool {
    matches!(
        c,
        '/' | '.' | '-' | '_' | ':' | '=' | ',' | ';' | '|' | '&' | '"' | '\'' | '(' | ')'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor(text: &str) -> Editor {
        let mut e = Editor::default();
        e.insert(text);
        e
    }

    #[test]
    fn typing_over_a_selection_replaces_it() {
        let mut e = editor("echo hello world");
        for _ in 0..5 {
            e.move_left(true);
        }
        assert_eq!(e.selected_text(), Some("world"));
        e.insert("X");
        assert_eq!(e.text(), "echo hello X");
    }

    #[test]
    fn word_moves_and_word_deletes() {
        let mut e = editor("git commit -m msg");
        e.word_left(false);
        assert_eq!(&e.text()[e.cursor()..], "msg");
        e.delete_word_back();
        assert_eq!(e.text(), "git commit -msg");
        e.reset();
        e.insert("ls ~/Documents/projects");
        e.delete_word_back();
        assert_eq!(e.text(), "ls ~/Documents/");
    }

    #[test]
    fn deleting_a_word_quickly_is_one_step_and_redo_reapplies() {
        let mut e = Editor {
            fake_now: Some(0),
            ..Default::default()
        };
        e.insert("git push");
        e.fake_now = Some(5000);
        for i in 0..4 {
            e.fake_now = Some(5000 + i * 50);
            e.backspace();
        }
        assert_eq!(e.text(), "git ");
        e.undo();
        assert_eq!(e.text(), "git push");
        e.redo();
        assert_eq!(e.text(), "git ");
    }

    #[test]
    fn fast_typing_undoes_word_by_word_and_a_pause_splits_a_word() {
        let mut e = Editor::default();
        for (i, c) in "one two".chars().enumerate() {
            e.fake_now = Some(i as u128 * 50);
            e.insert(&c.to_string());
        }
        e.fake_now = Some(2000); // a pause mid-word
        e.insert("s");
        e.undo();
        assert_eq!(e.text(), "one two");
        e.undo();
        assert_eq!(e.text(), "one");
        e.undo();
        assert_eq!(e.text(), "");
    }

    #[test]
    fn rows_wrap_and_cursor_and_clicks_map_to_them() {
        let mut e = editor("abcdef\nxy");
        assert_eq!(
            e.rows(4),
            vec![
                Row { start: 0, end: 4 },
                Row { start: 4, end: 6 },
                Row { start: 7, end: 9 }
            ]
        );
        assert_eq!(e.cursor_position(4), (2, 2));
        e.click(4, 1, 1, false);
        assert_eq!(e.cursor(), 5);
        assert!(e.move_up(4, false));
        assert_eq!(e.cursor(), 1);
        assert!(!e.move_up(4, false));
    }

    #[test]
    fn handles_wide_and_combined_characters() {
        let mut e = editor("aé日b");
        e.move_left(false);
        e.backspace();
        assert_eq!(e.text(), "aéb");
        assert_eq!(e.cursor_position(10), (0, 2));
    }
}
