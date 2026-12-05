//! Full-screen programs (vim, less): the emulator's screen, cell by cell.

use super::*;

pub(super) fn draw_full_screen(frame: &mut Frame, app: &App, area: Rect) {
    let size = app.emu.size();
    let buf = frame.buffer_mut();
    for y in 0..size.lines.min(area.height as usize) {
        for (x, (ch, style, spacer)) in app.emu.screen_row(y).enumerate() {
            if x >= area.width as usize {
                break;
            }
            let cell = &mut buf[(area.x + x as u16, area.y + y as u16)];
            // The second half of a wide character: ratatui skips it after drawing the first.
            if spacer {
                continue;
            }
            cell.set_char(if ch == '\0' { ' ' } else { ch });
            cell.set_style(to_style(style));
        }
    }
    if app.emu.mode().contains(TermMode::SHOW_CURSOR) {
        let cursor = app.emu.cursor();
        if cursor.line.0 >= 0 {
            frame.set_cursor_position(Position {
                x: area.x + cursor.column.0 as u16,
                y: area.y + cursor.line.0 as u16,
            });
        }
    }
}
