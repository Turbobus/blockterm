//! Drawing: the block list, the input box, the history list, and full-screen programs.
//! Reads the app's state and records where things landed (for the mouse); changes nothing else.

mod blocks;
mod file_tree;
mod format;
mod full_screen;
mod history;
mod input;

use blocks::draw_blocks;
pub use blocks::{RenderCache, Rendered, block_rows};
use file_tree::draw_file_tree;
use format::*;
use full_screen::draw_full_screen;
use history::draw_history;
use input::{draw_input, input_height};

use alacritty_terminal::term::TermMode;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout as Split, Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block as Frame_, BorderType, Borders, Clear, Paragraph};
use unicode_width::UnicodeWidthChar;
use unicode_width::UnicodeWidthStr;

use crate::app::{App, BlockRef, ButtonId, LIVE_ROWS, Look, RowRef, now_ms};
use crate::blocks::{Block, ShellState};
use crate::input::highlight::{Kind, Token};
use crate::search::Mode;
use crate::terminal::styled::{CellStyle, Col, StyledLine, printable};

const DIM: Color = Color::DarkGray;
/// A slightly lighter background: a selected block, text fields, quiet buttons.
const SHADE: Color = Color::Indexed(237);
/// Selected text: one even background under the text's own colours.
const SELECTION: Color = Color::Rgb(38, 79, 120);
const RUNNING: Color = Color::Yellow;
const FAILED: Color = Color::Red;
const MAX_INPUT_ROWS: usize = 8;
const HISTORY_ROWS: usize = 10;
const TREE_ROWS: usize = 16;

pub fn draw(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    app.pointer.clear_buttons();
    if app.emu.alt_screen() {
        draw_full_screen(frame, app, area);
        return;
    }
    let input_rows = input_height(app, area.width);
    let [blocks_area, input_area] =
        Split::vertical([Constraint::Min(1), Constraint::Length(input_rows)]).areas(area);
    app.layout.blocks = blocks_area;
    app.layout.input = input_area;
    draw_blocks(frame, app, blocks_area);
    draw_input(frame, app, input_area);
    app.layout.history_rows.clear();
    app.layout.tree_rows.clear();
    app.layout.tree = Rect::default();
    if app.file_tree.is_some() {
        draw_file_tree(frame, app, blocks_area);
    } else if app.history.is_some() {
        draw_history(frame, app, blocks_area);
    }
}

pub fn to_style(s: CellStyle) -> Style {
    let mut style = Style::new();
    if let Some(fg) = s.fg {
        style = style.fg(to_color(fg));
    }
    if let Some(bg) = s.bg {
        style = style.bg(to_color(bg));
    }
    let flags = [
        (CellStyle::BOLD, Modifier::BOLD),
        (CellStyle::DIM, Modifier::DIM),
        (CellStyle::ITALIC, Modifier::ITALIC),
        (CellStyle::UNDERLINE, Modifier::UNDERLINED),
        (CellStyle::INVERSE, Modifier::REVERSED),
        (CellStyle::STRIKE, Modifier::CROSSED_OUT),
    ];
    for (attr, modifier) in flags {
        if s.has(attr) {
            style = style.add_modifier(modifier);
        }
    }
    style
}

fn to_color(c: Col) -> Color {
    match c {
        Col::Ansi(n) | Col::Indexed(n) => Color::Indexed(n),
        Col::Rgb(r, g, b) => Color::Rgb(r, g, b),
    }
}
