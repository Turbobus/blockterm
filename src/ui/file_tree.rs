//! The folder picker above the input box: a path field, the file tree, and OK / Cancel.

use super::*;
use crate::app::{ButtonId, Look, TreeRowHit};
use crate::file_tree::Focus;

/// Background of the path field, so it reads as a place to type.
const FIELD_BG: Color = Color::Indexed(236);

pub(super) fn draw_file_tree(frame: &mut Frame, app: &mut App, blocks_area: Rect) {
    let Some(tree) = &mut app.file_tree else {
        return;
    };
    let rows = tree.rows();
    let tree_height = rows.len().clamp(1, TREE_ROWS);
    // Border, path field, tree, buttons, border.
    let height = (tree_height as u16 + 4).min(blocks_area.height);
    let area = Rect {
        x: blocks_area.x,
        y: blocks_area.y + blocks_area.height - height,
        width: blocks_area.width,
        height,
    };
    let border = Frame_::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(DIM))
        .title_top(Line::from(Span::styled(
            " Select folder ",
            Style::new().add_modifier(Modifier::BOLD),
        )));
    let inner = border.inner(area);
    frame.render_widget(Clear, area);
    frame.render_widget(border, area);
    app.layout.tree = area;
    if inner.height < 3 || inner.width < 10 {
        return;
    }
    let tree_area = Rect {
        y: inner.y + 1,
        height: inner.height - 2,
        ..inner
    };

    // The tree, scrolled so the selection stays in view after keys.
    let visible = tree_area.height as usize;
    let selected_row = rows.iter().position(|r| r.id == tree.selected());
    let mut scroll = tree.scroll;
    if tree.follow_selection
        && let Some(at) = selected_row
    {
        scroll = scroll.min(at).max((at + 1).saturating_sub(visible));
    }
    scroll = scroll.min(rows.len().saturating_sub(visible));
    let mut lines = Vec::new();
    let mut hits = Vec::new();
    for (offset, row) in rows.iter().skip(scroll).take(visible).enumerate() {
        let indent = 1 + row.depth * 2;
        let arrow = match (row.is_dir, row.expanded) {
            (false, _) => " ",
            (true, false) => "▸",
            (true, true) => "▾",
        };
        let name_style = if row.is_dir {
            Style::new().fg(Color::Blue).add_modifier(Modifier::BOLD)
        } else {
            Style::new()
        };
        let mut spans = vec![
            Span::raw(" ".repeat(indent)),
            Span::styled(format!("{arrow} "), Style::new().fg(DIM)),
            Span::styled(row.name.to_string(), name_style),
        ];
        if let Some(error) = row.error {
            spans.push(Span::styled(format!("  {error}"), Style::new().fg(DIM)));
        }
        let mut line = Line::from(spans);
        if row.id == tree.selected() {
            // One even highlight across the row: reversing coloured names gives a patchwork.
            let highlight = if tree.focus == Focus::Tree {
                Style::new().fg(Color::Black).bg(Color::Cyan)
            } else {
                Style::new().bg(FIELD_BG)
            };
            for span in &mut line.spans {
                span.style = span.style.patch(highlight);
            }
            line = line.style(highlight);
        }
        lines.push(line);
        hits.push(TreeRowHit {
            row: tree_area.y + offset as u16,
            id: row.id,
            arrow_col: tree_area.x + indent as u16,
            is_dir: row.is_dir,
        });
    }
    frame.render_widget(Paragraph::new(lines), tree_area);
    tree.scroll = scroll;
    app.layout.tree_rows = hits;

    // The path field on top; scrolled sideways so the cursor stays in view.
    let field = Rect {
        x: inner.x + 1,
        width: inner.width - 2,
        height: 1,
        ..inner
    };
    let text = tree.field.text();
    let cursor_col = text[..tree.field.cursor()].width();
    let width = field.width as usize;
    let scroll = (cursor_col + 1).saturating_sub(width);
    let shown: String = skip_columns(text, scroll);
    frame.render_widget(
        Paragraph::new(Span::raw(shown)).style(Style::new().bg(FIELD_BG)),
        field,
    );
    app.layout.tree_field = field;
    app.layout.tree_field_scroll = scroll;
    if tree.focus == Focus::Field {
        frame.set_cursor_position(Position {
            x: field.x + (cursor_col - scroll) as u16,
            y: field.y,
        });
    }

    // Hints on the left, buttons on the right of the last row.
    let bottom = inner.y + inner.height - 1;
    let hint = if tree.show_hidden {
        " ←→ open · tab path · ctrl+h hide hidden"
    } else {
        " ←→ open · tab path · ctrl+h show hidden"
    };
    frame.render_widget(
        Paragraph::new(Span::styled(hint, Style::new().fg(DIM))),
        Rect {
            y: bottom,
            height: 1,
            ..inner
        },
    );
    let ok = " OK ";
    let cancel = " Cancel ";
    let ok_rect = Rect {
        x: inner.x + inner.width - ok.len() as u16 - 1,
        y: bottom,
        width: ok.len() as u16,
        height: 1,
    };
    let cancel_rect = Rect {
        x: ok_rect.x - cancel.len() as u16 - 1,
        width: cancel.len() as u16,
        ..ok_rect
    };
    let ok_look = app.pointer.button(ok_rect, ButtonId::TreeOk);
    let cancel_look = app.pointer.button(cancel_rect, ButtonId::TreeCancel);
    frame.render_widget(
        Clear,
        Rect {
            x: cancel_rect.x - 1,
            width: ok_rect.x + ok_rect.width - cancel_rect.x + 1,
            ..ok_rect
        },
    );
    frame.render_widget(
        Paragraph::new(Span::styled(cancel, button_style(cancel_look, false))),
        cancel_rect,
    );
    frame.render_widget(
        Paragraph::new(Span::styled(ok, button_style(ok_look, true))),
        ok_rect,
    );
}

/// Buttons: OK stands out; both light up under the mouse and darken while held.
pub(super) fn button_style(look: Look, primary: bool) -> Style {
    let base = match (look, primary) {
        (Look::Pressed, _) => Style::new().fg(Color::Black).bg(Color::Blue),
        (Look::Hover, _) => Style::new().fg(Color::Black).bg(Color::Cyan),
        (Look::Normal, true) => Style::new().fg(Color::Black).bg(Color::Gray),
        (Look::Normal, false) => Style::new().bg(FIELD_BG),
    };
    if primary {
        base.add_modifier(Modifier::BOLD)
    } else {
        base
    }
}

/// The text after its first `columns` columns.
fn skip_columns(text: &str, columns: usize) -> String {
    let mut skipped = 0;
    let mut chars = text.chars();
    while skipped < columns {
        match chars.next() {
            Some(c) => skipped += c.width().unwrap_or(0),
            None => break,
        }
    }
    chars.collect()
}
