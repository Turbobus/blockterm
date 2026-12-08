//! Selecting text in the blocks with the mouse, and copying it. A selection is kept by block,
//! rendered row and column, not by screen row, so it stays on its text while output scrolls.
//! A click without a drag still selects the whole block (copy, rerun, edit).

use super::*;
use ratatui::text::Line;
use unicode_width::UnicodeWidthChar;

/// A block in the list: a finished one, or the command running now (always last).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum BlockRef {
    Finished(usize),
    Running,
}

/// A rendered row of a block (the rows `ui` draws at the current width).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct RowRef {
    pub block: BlockRef,
    pub row: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct TextPos {
    pub row: RowRef,
    pub col: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextSelection {
    pub anchor: TextPos,
    pub head: TextPos,
}

impl TextSelection {
    fn range(&self) -> (TextPos, TextPos) {
        (self.anchor.min(self.head), self.anchor.max(self.head))
    }

    /// The selected columns of a row, `from..to` (`to` is `usize::MAX` to the end of the row).
    pub fn cols_on(&self, row: RowRef) -> Option<(usize, usize)> {
        let (start, end) = self.range();
        if row < start.row || row > end.row {
            return None;
        }
        let from = if row == start.row { start.col } else { 0 };
        let to = if row == end.row {
            end.col + 1
        } else {
            usize::MAX
        };
        Some((from, to))
    }

    fn blocks(&self, finished: usize) -> Vec<BlockRef> {
        let (start, end) = self.range();
        let first = match start.row.block {
            BlockRef::Finished(i) => i,
            BlockRef::Running => finished,
        };
        let last = match end.row.block {
            BlockRef::Finished(i) => i + 1,
            BlockRef::Running => finished,
        };
        let mut blocks: Vec<_> = (first..last.min(finished))
            .map(BlockRef::Finished)
            .collect();
        if end.row.block == BlockRef::Running {
            blocks.push(BlockRef::Running);
        }
        blocks
    }

    /// The running command finished and became block `index`: its rows stay selected.
    fn running_finished(&mut self, index: usize) {
        for pos in [&mut self.anchor, &mut self.head] {
            if pos.row.block == BlockRef::Running {
                pos.row.block = BlockRef::Finished(index);
            }
        }
    }
}

/// The text of columns `from..to` of a drawn row.
fn row_text(line: &Line, from: usize, to: usize) -> String {
    let mut text = String::new();
    let mut col = 0;
    for ch in line.spans.iter().flat_map(|s| s.content.chars()) {
        if col >= to {
            break;
        }
        if col >= from {
            text.push(ch);
        }
        col += ch.width().unwrap_or(0);
    }
    text
}

/// Double-click selects a word, triple-click a whole line; dragging after either goes on by
/// words or lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unit {
    Char,
    Word,
    Line,
}

/// A press in the blocks: what it selected (one position for a single click), by what unit a
/// drag extends it, and whether it has been dragged.
#[derive(Clone, Copy, Debug)]
pub(super) struct Drag {
    start: TextPos,
    end: TextPos,
    unit: Unit,
    dragged: bool,
}

/// Presses this close together, on the same cell, count as a double or triple click.
const MULTI_CLICK_MS: i64 = 500;
/// The column of a line's end, for a whole-line selection (past any row's width).
const LINE_END: usize = usize::MAX / 2;

/// Part of a word for double-click: everything but spaces and the marks that usually stand
/// around a word, so a path, URL or `key=value` is selected whole.
fn is_word(ch: char) -> bool {
    !ch.is_whitespace() && !"\"'`()[]{}<>,;|".contains(ch)
}

/// The word around `at` in a line's characters (each with its position).
fn word_bounds(line: &[(TextPos, char)], at: TextPos) -> Option<(TextPos, TextPos)> {
    let width = |ch: char| ch.width().unwrap_or(1).max(1);
    let i = line
        .iter()
        .position(|&(p, ch)| p.row == at.row && p.col <= at.col && at.col < p.col + width(ch))?;
    if !is_word(line[i].1) {
        return None;
    }
    let first = (0..i)
        .rev()
        .take_while(|&j| is_word(line[j].1))
        .last()
        .unwrap_or(i);
    let last = (i + 1..line.len())
        .take_while(|&j| is_word(line[j].1))
        .last()
        .unwrap_or(i);
    let (mut end, ch) = line[last];
    end.col += width(ch) - 1;
    Some((line[first].0, end))
}

impl App {
    /// Where the mouse is in the blocks' text, if over a block's row.
    fn text_pos_at(&self, col: u16, row: u16) -> Option<TextPos> {
        let area = self.layout.blocks;
        let index = row.checked_sub(area.y)? as usize;
        let row = (*self.layout.block_rows.get(index)?)?;
        Some(TextPos {
            row,
            col: col.saturating_sub(area.x) as usize,
        })
    }

    /// The first and last row of the line `row` is part of (a long line wraps over several).
    fn line_rows(&mut self, row: RowRef) -> (ui::Rendered, usize, usize) {
        let rows = ui::block_rows(self, row.block, self.layout.blocks.width.max(1));
        let mut first = row.row.min(rows.lines.len().saturating_sub(1));
        while first > 0 && rows.wraps[first - 1] {
            first -= 1;
        }
        let mut last = first;
        while last + 1 < rows.lines.len() && rows.wraps[last] {
            last += 1;
        }
        (rows, first, last)
    }

    /// The span of text a press at `pos` selects, by unit.
    fn unit_at(&mut self, pos: TextPos, unit: Unit) -> (TextPos, TextPos) {
        let at = |row, col| TextPos {
            row: RowRef {
                block: pos.row.block,
                row,
            },
            col,
        };
        match unit {
            Unit::Char => (pos, pos),
            Unit::Word => {
                let (rows, first, last) = self.line_rows(pos.row);
                let mut chars = Vec::new();
                for row in first..=last {
                    let mut col = 0;
                    for ch in rows.lines[row].spans.iter().flat_map(|s| s.content.chars()) {
                        chars.push((at(row, col), ch));
                        col += ch.width().unwrap_or(0);
                    }
                }
                word_bounds(&chars, pos).unwrap_or((pos, pos))
            }
            Unit::Line => {
                let (_, first, last) = self.line_rows(pos.row);
                (at(first, 0), at(last, LINE_END))
            }
        }
    }

    /// Counts quick presses on the same cell: 1, 2, 3, then 1 again.
    fn click_count(&mut self, col: u16, row: u16) -> u8 {
        let now = now_ms();
        let count = match self.clicks {
            Some((c, r, at, n)) if (c, r) == (col, row) && now - at < MULTI_CLICK_MS => n % 3 + 1,
            _ => 1,
        };
        self.clicks = Some((col, row, now, count));
        count
    }

    /// `extend` (Shift held): the selection grows or shrinks to the press; without one, it
    /// runs from the last click.
    pub(super) fn press_in_blocks(&mut self, col: u16, row: u16, extend: bool) {
        let Some(pos) = self.text_pos_at(col, row) else {
            self.text_selection = None;
            self.drag = None;
            return;
        };
        let from = self.text_selection.map(|s| s.anchor).or(self.last_press);
        if extend && let Some(anchor) = from {
            self.text_selection = Some(TextSelection { anchor, head: pos });
            self.drag = Some(Drag {
                start: anchor,
                end: anchor,
                unit: Unit::Char,
                dragged: true,
            });
            return;
        }
        let unit = match self.click_count(col, row) {
            1 => Unit::Char,
            2 => Unit::Word,
            _ => Unit::Line,
        };
        let (start, end) = self.unit_at(pos, unit);
        self.last_press = Some(start);
        self.text_selection =
            (unit != Unit::Char && start != end || unit == Unit::Line).then_some(TextSelection {
                anchor: start,
                head: end,
            });
        if unit != Unit::Char {
            self.selected = None;
        }
        self.drag = Some(Drag {
            start,
            end,
            unit,
            dragged: unit != Unit::Char,
        });
    }

    /// Dragging past the top or bottom scrolls, so a selection can be longer than the screen.
    pub(super) fn drag_in_blocks(&mut self, col: u16, row: u16) {
        let Some(drag) = self.drag else {
            return;
        };
        let area = self.layout.blocks;
        let bottom = area.y + area.height.saturating_sub(1);
        if row < area.y {
            self.scroll += 1;
        } else if row > bottom {
            self.scroll = self.scroll.saturating_sub(1);
        }
        let Some(pos) = self.text_pos_at(col, row.clamp(area.y, bottom)) else {
            return;
        };
        let (from, to) = self.unit_at(pos, drag.unit);
        // Back from where it started, the selection runs from the start's end, so the word
        // or line first chosen stays selected.
        let selection = if from < drag.start {
            TextSelection {
                anchor: drag.end,
                head: from,
            }
        } else {
            TextSelection {
                anchor: drag.start,
                head: to.max(drag.end),
            }
        };
        self.drag = Some(Drag {
            dragged: true,
            ..drag
        });
        self.selected = None;
        self.text_selection = Some(selection);
    }

    /// A press and release without a drag is a click: it selects or deselects the block.
    pub(super) fn release_in_blocks(&mut self) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        if !drag.dragged {
            let hit = match drag.start.row.block {
                BlockRef::Finished(i) => Some(i),
                BlockRef::Running => None,
            };
            self.selected = if hit == self.selected { None } else { hit };
        }
    }

    pub(super) fn running_finished(&mut self, index: usize) {
        if let Some(selection) = &mut self.text_selection {
            selection.running_finished(index);
        }
        let drag = self.drag.as_mut().map(|d| [&mut d.start, &mut d.end]);
        let positions = drag.into_iter().flatten().chain(self.last_press.as_mut());
        for pos in positions.filter(|p| p.row.block == BlockRef::Running) {
            pos.row.block = BlockRef::Finished(index);
        }
    }

    pub(super) fn copy_text_selection(&mut self) {
        let Some(selection) = self.text_selection.take() else {
            return;
        };
        let width = self.layout.blocks.width.max(1);
        let mut text = String::new();
        for block in selection.blocks(self.blocks.len()) {
            let rows = ui::block_rows(self, block, width);
            for (i, line) in rows.lines.iter().enumerate() {
                let Some((from, to)) = selection.cols_on(RowRef { block, row: i }) else {
                    continue;
                };
                let part = row_text(line, from, to);
                // A long line wrapped onto the next row is one line of text.
                if rows.wraps[i] && to >= width as usize {
                    text.push_str(&part);
                } else {
                    text.push_str(part.trim_end());
                    text.push('\n');
                }
            }
        }
        let text = text.trim_end_matches('\n');
        if text.is_empty() {
            return;
        }
        let text = text.to_string();
        self.copy(&text, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::text::Span;

    fn pos(block: BlockRef, row: usize, col: usize) -> TextPos {
        TextPos {
            row: RowRef { block, row },
            col,
        }
    }

    #[test]
    fn selects_columns_from_the_anchor_to_the_head_either_way() {
        let a = pos(BlockRef::Finished(1), 2, 4);
        let b = pos(BlockRef::Running, 0, 1);
        for selection in [
            TextSelection { anchor: a, head: b },
            TextSelection { anchor: b, head: a },
        ] {
            assert_eq!(selection.cols_on(a.row), Some((4, usize::MAX)));
            assert_eq!(
                selection.cols_on(RowRef {
                    block: BlockRef::Finished(2),
                    row: 0
                }),
                Some((0, usize::MAX))
            );
            assert_eq!(selection.cols_on(b.row), Some((0, 2)));
            assert_eq!(
                selection.cols_on(RowRef {
                    block: BlockRef::Finished(1),
                    row: 1
                }),
                None
            );
            assert_eq!(
                selection.blocks(3),
                vec![
                    BlockRef::Finished(1),
                    BlockRef::Finished(2),
                    BlockRef::Running
                ]
            );
        }
    }

    #[test]
    fn reads_columns_of_a_row_by_width() {
        let line = Line::from(vec![Span::raw("ab"), Span::raw("界cd")]);
        assert_eq!(row_text(&line, 1, 4), "b界");
        assert_eq!(row_text(&line, 2, usize::MAX), "界cd");
    }

    #[test]
    fn a_finished_command_keeps_its_selection() {
        let mut selection = TextSelection {
            anchor: pos(BlockRef::Finished(0), 0, 0),
            head: pos(BlockRef::Running, 3, 2),
        };
        selection.running_finished(5);
        assert_eq!(selection.head, pos(BlockRef::Finished(5), 3, 2));
    }

    #[test]
    fn a_double_click_takes_the_whole_word_across_a_wrap() {
        let row = |r| RowRef {
            block: BlockRef::Finished(0),
            row: r,
        };
        // "cat ~/a/b.txt|x" wrapped after "cat ~/a": the path goes on in the next row.
        let mut line = Vec::new();
        for (r, text) in [(0, "cat ~/a"), (1, "/b.txt|x")] {
            for (col, ch) in text.chars().enumerate() {
                line.push((TextPos { row: row(r), col }, ch));
            }
        }
        let at = |r, col| TextPos { row: row(r), col };
        assert_eq!(word_bounds(&line, at(0, 5)), Some((at(0, 4), at(1, 5))));
        assert_eq!(word_bounds(&line, at(0, 3)), None, "a space is no word");
        assert_eq!(word_bounds(&line, at(1, 7)), Some((at(1, 7), at(1, 7))));
    }
}
