//! The hidden terminal the shell writes to: an `alacritty_terminal` grid plus its parser.
//!
//! Lines are addressed with alacritty's `Line`: 0 is the top of the screen, negative lines are
//! scrollback. Callers that need a position to survive scrolling keep it together with the
//! history size at that moment (see [`Anchor`]).

use std::sync::mpsc::{self, Receiver, Sender};

use alacritty_terminal::event::{Event as TermEvent, EventListener};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::vte::ansi::{self, Color, NamedColor, Processor};

use crate::terminal::styled::{CellStyle, Col, StyledLine};

/// Rows of scrollback kept while a command runs; the block's output is cut beyond this.
pub const SCROLLBACK: usize = 20_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub columns: usize,
    pub lines: usize,
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.lines
    }
    fn screen_lines(&self) -> usize {
        self.lines
    }
    fn columns(&self) -> usize {
        self.columns
    }
}

/// Forwards the emulator's requests (replies to queries, clipboard writes) to the app.
#[derive(Clone)]
pub struct Listener(Sender<TermEvent>);

impl EventListener for Listener {
    fn send_event(&self, event: TermEvent) {
        let _ = self.0.send(event);
    }
}

/// A row that keeps pointing at the same content while output scrolls it into history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Anchor {
    line: i32,
    history: usize,
}

pub struct Emulator {
    term: Term<Listener>,
    parser: Processor,
    events: Receiver<TermEvent>,
}

impl Emulator {
    pub fn new(size: Size) -> Self {
        let (tx, events) = mpsc::channel();
        let config = Config {
            scrolling_history: SCROLLBACK,
            kitty_keyboard: true,
            ..Config::default()
        };
        Self {
            term: Term::new(config, &size, Listener(tx)),
            parser: Processor::new(),
            events,
        }
    }

    pub fn advance(&mut self, bytes: &[u8]) {
        self.parser.advance(&mut self.term, bytes);
    }

    /// Requests the emulator made while parsing (e.g. a cursor position report to send back).
    pub fn drain_events(&self) -> Vec<TermEvent> {
        self.events.try_iter().collect()
    }

    pub fn resize(&mut self, size: Size) {
        self.term.resize(size);
    }

    pub fn size(&self) -> Size {
        Size {
            columns: self.term.columns(),
            lines: self.term.screen_lines(),
        }
    }

    pub fn mode(&self) -> TermMode {
        *self.term.mode()
    }

    pub fn alt_screen(&self) -> bool {
        self.term.mode().contains(TermMode::ALT_SCREEN)
    }

    /// The cursor shape the program asked for.
    pub fn cursor_style(&self) -> ansi::CursorStyle {
        self.term.cursor_style()
    }

    pub fn cursor(&self) -> Point {
        self.term.grid().cursor.point
    }

    pub fn history_size(&self) -> usize {
        self.term.grid().history_size()
    }

    /// Forgets the scrollback; on-screen rows stay. Called when a command starts, so the
    /// command's own output is all that history holds.
    pub fn clear_history(&mut self) {
        self.term.grid_mut().clear_history();
        self.term.scroll_display(Scroll::Bottom);
    }

    pub fn anchor_at_cursor(&self) -> Anchor {
        Anchor {
            line: self.cursor().line.0,
            history: self.history_size(),
        }
    }

    /// Where an anchored row is now, or `None` if it scrolled out of history.
    pub fn resolve(&self, anchor: Anchor) -> Option<Line> {
        let scrolled = self.history_size().saturating_sub(anchor.history) as i32;
        let line = anchor.line - scrolled;
        (line >= -(self.history_size() as i32)).then_some(Line(line))
    }

    pub fn topmost_line(&self) -> Line {
        self.term.grid().topmost_line()
    }

    /// Logical lines from `first` to `last` (inclusive), soft wraps joined, colours kept.
    pub fn logical_lines(&self, first: Line, last: Line) -> Vec<StyledLine> {
        let grid = self.term.grid();
        let first = first.max(grid.topmost_line());
        let last = last.min(grid.bottommost_line());
        let mut lines = Vec::new();
        let mut current = StyledLine::default();
        let mut row = first;
        while row <= last {
            let cells = &grid[row];
            let columns = grid.columns();
            let wrapped = cells[Column(columns - 1)].flags.contains(Flags::WRAPLINE);
            for col in 0..columns {
                let cell = &cells[Column(col)];
                if cell
                    .flags
                    .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
                {
                    continue;
                }
                let ch = if cell.flags.contains(Flags::HIDDEN) {
                    ' '
                } else {
                    cell.c
                };
                current.push(ch, cell_style(cell));
                if let Some(zero_width) = cell.zerowidth() {
                    for &c in zero_width {
                        current.push(c, cell_style(cell));
                    }
                }
            }
            if !wrapped {
                current.trim_end();
                lines.push(std::mem::take(&mut current));
            }
            row += 1;
        }
        if !current.spans.is_empty() {
            current.trim_end();
            lines.push(current);
        }
        lines
    }

    /// Text on one row from a column to its end, plus following soft-wrapped rows.
    pub fn text_from(&self, line: Line, column: usize, until: Line) -> String {
        let grid = self.term.grid();
        let mut out = String::new();
        let mut row = line.max(grid.topmost_line());
        let mut col = column;
        while row <= until.min(grid.bottommost_line()) {
            let cells = &grid[row];
            for c in col..grid.columns() {
                let cell = &cells[Column(c)];
                if !cell
                    .flags
                    .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
                {
                    out.push(cell.c);
                }
            }
            if !cells[Column(grid.columns() - 1)]
                .flags
                .contains(Flags::WRAPLINE)
            {
                out = out.trim_end().to_string();
                out.push('\n');
            }
            col = 0;
            row += 1;
        }
        out.trim_end().to_string()
    }

    /// One screen row as cells, for drawing full-screen programs.
    pub fn screen_row(&self, row: usize) -> impl Iterator<Item = (char, CellStyle, bool)> + '_ {
        let grid = self.term.grid();
        let offset = grid.display_offset() as i32;
        let cells = &grid[Line(row as i32 - offset)];
        (0..grid.columns()).map(move |c| {
            let cell = &cells[Column(c)];
            let spacer = cell
                .flags
                .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER);
            (cell.c, cell_style(cell), spacer)
        })
    }
}

pub fn cell_style(cell: &Cell) -> CellStyle {
    let mut attrs = 0;
    let f = cell.flags;
    if f.contains(Flags::BOLD) {
        attrs |= CellStyle::BOLD;
    }
    if f.contains(Flags::DIM) {
        attrs |= CellStyle::DIM;
    }
    if f.contains(Flags::ITALIC) {
        attrs |= CellStyle::ITALIC;
    }
    if f.intersects(Flags::UNDERLINE | Flags::DOUBLE_UNDERLINE | Flags::UNDERCURL) {
        attrs |= CellStyle::UNDERLINE;
    }
    if f.contains(Flags::INVERSE) {
        attrs |= CellStyle::INVERSE;
    }
    if f.contains(Flags::STRIKEOUT) {
        attrs |= CellStyle::STRIKE;
    }
    let (fg, fg_dim) = colour(cell.fg);
    let (bg, _) = colour(cell.bg);
    if fg_dim {
        attrs |= CellStyle::DIM;
    }
    CellStyle { fg, bg, attrs }
}

/// The colour, and whether it was one of the "dim" named colours.
fn colour(color: Color) -> (Option<Col>, bool) {
    match color {
        Color::Spec(ansi::Rgb { r, g, b }) => (Some(Col::Rgb(r, g, b)), false),
        Color::Indexed(i) if i < 16 => (Some(Col::Ansi(i)), false),
        Color::Indexed(i) => (Some(Col::Indexed(i)), false),
        Color::Named(named) => {
            let n = named as usize;
            if n < 16 {
                (Some(Col::Ansi(n as u8)), false)
            } else if (NamedColor::DimBlack as usize..=NamedColor::DimWhite as usize).contains(&n) {
                (
                    Some(Col::Ansi((n - NamedColor::DimBlack as usize) as u8)),
                    true,
                )
            } else {
                // Foreground, Background, Cursor, BrightForeground, DimForeground: the default.
                (None, named == NamedColor::DimForeground)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn emulator(columns: usize, lines: usize) -> Emulator {
        Emulator::new(Size { columns, lines })
    }

    #[test]
    fn logical_lines_join_soft_wraps_and_keep_colours() {
        let mut e = emulator(5, 4);
        e.advance(b"abcdefg\r\n\x1b[31mred\x1b[0m\r\n");
        let lines = e.logical_lines(Line(0), Line(2));
        assert_eq!(lines[0].plain_text(), "abcdefg");
        assert_eq!(lines[1].plain_text(), "red");
        assert_eq!(lines[1].spans[0].style.fg, Some(Col::Ansi(1)));
    }

    #[test]
    fn full_screen_programs_draw_from_the_top_of_the_alternate_screen() {
        let mut e = emulator(20, 10);
        e.advance(b"line one\r\nline two\r\n");
        e.advance(b"\x1b[?1049h\x1b[H\x1b[2Jhello");
        assert!(e.alt_screen());
        let row: String = e.screen_row(0).map(|(c, _, _)| c).collect();
        assert_eq!(row.trim_end(), "hello");
    }

    #[test]
    fn anchor_follows_scrolling_into_history() {
        let mut e = emulator(10, 3);
        e.advance(b"first\r\n");
        let anchor = Anchor {
            line: 0,
            history: e.history_size(),
        };
        e.advance(b"a\r\nb\r\nc\r\nd\r\n");
        let line = e.resolve(anchor).unwrap();
        assert_eq!(e.logical_lines(line, line)[0].plain_text(), "first");
    }

    #[test]
    fn answers_and_tracks_kitty_keyboard_protocol() {
        let mut e = emulator(20, 10);
        e.advance(b"\x1b[?u");
        assert!(matches!(
            e.drain_events().as_slice(),
            [TermEvent::PtyWrite(reply)] if reply == "\x1b[?0u"
        ));

        e.advance(b"\x1b[>1u");
        assert!(e.mode().contains(TermMode::DISAMBIGUATE_ESC_CODES));

        e.advance(b"\x1b[<u");
        assert!(!e.mode().intersects(TermMode::KITTY_KEYBOARD_PROTOCOL));
    }
}
