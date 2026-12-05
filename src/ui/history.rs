//! The history list above the input box.

use super::*;

pub(super) fn draw_history(frame: &mut Frame, app: &mut App, blocks_area: Rect) {
    let Some(view) = &app.history else { return };
    let count = view.items.len().min(HISTORY_ROWS);
    // List rows, the search line, and the border.
    let height = (count.max(1) as u16 + 3).min(blocks_area.height);
    let area = Rect {
        x: blocks_area.x,
        y: blocks_area.y + blocks_area.height - height,
        width: blocks_area.width,
        height,
    };
    let first = view
        .index
        .saturating_sub(count / 2)
        .min(view.items.len().saturating_sub(count));
    let inner_width = area.width.saturating_sub(4) as usize;
    let mut lines = Vec::new();
    let mut rows = Vec::new();
    // Newest closest to the input box: the list reads upwards.
    for (offset, index) in (first..first + count).rev().enumerate() {
        let item = &view.items[index];
        let selected = index == view.index;
        let duration = item.entry.duration_ms.map_or(String::new(), fmt_duration);
        let age = ago(item.entry.at);
        let failed = matches!(item.entry.exit, Some(c) if c != 0);
        let base = if selected {
            Style::new().add_modifier(Modifier::REVERSED)
        } else {
            Style::new()
        };
        // Command on the left; how long it took and when it ran on the right.
        let meta = [duration, age]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        let room = inner_width.saturating_sub(meta.width() + 4);
        let command = highlighted(&item.entry.command, &item.positions, room, base);
        let used: usize = command.iter().map(|s| s.content.width()).sum();
        let gap = inner_width.saturating_sub(used + meta.width() + 2).max(1);
        let mut spans = vec![Span::styled(
            "● ",
            Style::new().fg(if failed { FAILED } else { DIM }),
        )];
        spans.extend(command);
        spans.push(Span::raw(" ".repeat(gap)));
        spans.push(Span::styled(meta, Style::new().fg(DIM)));
        lines.push(Line::from(spans));
        rows.push((area.y + 1 + offset as u16, index));
    }
    if view.items.is_empty() {
        lines.push(Line::from(Span::styled(
            "  no matches · tab for the next mode",
            Style::new().fg(DIM),
        )));
    }
    let query_y = area.y + area.height.saturating_sub(2);
    lines.push(Line::from(vec![
        Span::styled("❯ ", Style::new().fg(RUNNING)),
        Span::raw(view.query.clone()),
    ]));
    app.layout.history_rows = rows;
    let title = Line::from(vec![
        Span::raw(" "),
        Span::styled(
            view.mode.name(),
            Style::new()
                .fg(mode_color(view.mode))
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!(" · {} · tab: next mode ", view.items.len()),
            Style::new().fg(DIM),
        ),
    ]);
    let border = Frame_::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(DIM))
        .title_top(title);
    let inner = border.inner(area);
    frame.render_widget(Clear, area);
    frame.render_widget(border, area);
    frame.render_widget(
        Paragraph::new(lines),
        Rect {
            x: inner.x + 1,
            width: inner.width.saturating_sub(1),
            ..inner
        },
    );
    let query_x = inner.x + 1 + 2 + view.query.width() as u16;
    frame.set_cursor_position(Position {
        x: query_x.min(inner.x + inner.width.saturating_sub(1)),
        y: query_y,
    });
}

/// Each history mode in its own colour, so the current one stands out.
pub(super) fn mode_color(mode: Mode) -> Color {
    match mode {
        Mode::Global => Color::Blue,
        Mode::Session => Color::Green,
        Mode::Directory => Color::Yellow,
        Mode::Workspace => Color::Magenta,
    }
}

/// A command's first line cut to `room` columns, with the matched characters bold and underlined.
pub(super) fn highlighted(
    command: &str,
    positions: &[usize],
    room: usize,
    base: Style,
) -> Vec<Span<'static>> {
    let first_line = command.lines().next().unwrap_or_default();
    let more = command.contains('\n');
    let mut spans = Vec::new();
    let mut used = 0;
    let mut run = String::new();
    let mut run_hit = false;
    for (i, ch) in first_line.char_indices() {
        let w = ch.width().unwrap_or(0);
        if used + w + 1 > room {
            run.push('…');
            break;
        }
        let hit = positions.binary_search(&i).is_ok();
        if hit != run_hit && !run.is_empty() {
            spans.push(match_span(std::mem::take(&mut run), run_hit, base));
        }
        run_hit = hit;
        run.push(ch);
        used += w;
    }
    if more && used + 2 <= room {
        run.push_str(" …");
    }
    if !run.is_empty() {
        spans.push(match_span(run, run_hit, base));
    }
    spans
}

pub(super) fn match_span(text: String, hit: bool, base: Style) -> Span<'static> {
    let style = if hit {
        base.add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
            .fg(Color::Yellow)
    } else {
        base
    };
    Span::styled(text, style)
}
