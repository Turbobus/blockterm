//! The input box: the folder line, syntax colours, selection, hints.

use super::*;

pub(super) fn input_height(app: &App, width: u16) -> u16 {
    if app.tracker.state() == ShellState::Running {
        return 3;
    }
    let rows = app
        .editor
        .rows(width.saturating_sub(2) as usize)
        .len()
        .clamp(1, MAX_INPUT_ROWS);
    rows as u16 + 2
}

pub(super) fn draw_input(frame: &mut Frame, app: &mut App, area: Rect) {
    let running = app.tracker.state() == ShellState::Running;
    // The path is a button that opens the folder picker (not while a command runs).
    let path = tilde(app.tracker.cwd());
    let path_rect = Rect {
        x: area.x + 1,
        y: area.y,
        width: (path.width() as u16).min(area.width.saturating_sub(1)),
        height: 1,
    };
    let path_look = if running {
        Look::Normal
    } else {
        app.pointer.button(path_rect, ButtonId::Path)
    };
    let mut title = vec![Span::raw(" "), Span::styled(path, path_style(path_look))];
    if let Some(branch) = crate::git::branch(app.tracker.cwd()) {
        title.push(Span::styled(format!("  {branch}"), Style::new().fg(DIM)));
    }
    title.push(Span::raw(" "));
    // Lines above and below only, like Claude Code's input.
    let mut border = Frame_::new()
        .borders(Borders::TOP | Borders::BOTTOM)
        .border_style(Style::new().fg(if running { RUNNING } else { DIM }))
        .title_top(Line::from(title));
    if let Some(update) = &app.update {
        let text = if app.restart_pending {
            format!(
                " ↑ {} · restarts when this command is done ",
                update.version
            )
        } else {
            format!(" ↑ blockterm {} installed · restart ", update.version)
        };
        let width = text.width() as u16;
        let rect = Rect {
            x: area.right().saturating_sub(width),
            y: area.y,
            width: width.min(area.width),
            height: 1,
        };
        let look = app.pointer.button(rect, ButtonId::Restart);
        border =
            border.title_top(Line::from(Span::styled(text, update_style(look))).right_aligned());
    }
    let hint = footer(app);
    if !hint.is_empty() {
        let done = app.notice.as_ref().is_some_and(|n| n.done);
        let style = if done {
            Style::new().fg(Color::Green).add_modifier(Modifier::BOLD)
        } else {
            Style::new().fg(DIM)
        };
        border = border
            .title_bottom(Line::from(Span::styled(format!(" {hint} "), style)).right_aligned());
    }
    let inner = border.inner(area);
    let text_area = Rect {
        x: inner.x + 1,
        width: inner.width.saturating_sub(2),
        ..inner
    };
    app.layout.input_text = text_area;
    frame.render_widget(border, area);

    if running {
        let block = app.tracker.running();
        let command = block
            .map(|b| b.command.lines().next().unwrap_or_default().to_string())
            .unwrap_or_default();
        let line = Line::from(vec![
            Span::styled("running ", Style::new().fg(RUNNING)),
            Span::styled(command, Style::new().add_modifier(Modifier::BOLD)),
            Span::styled("  · keys go to the program", Style::new().fg(DIM)),
        ]);
        frame.render_widget(Paragraph::new(line), text_area);
        return;
    }
    if app.editor.is_empty() {
        frame.render_widget(
            Paragraph::new(Span::styled("Type a command…", Style::new().fg(DIM))),
            text_area,
        );
        frame.set_cursor_position(Position {
            x: text_area.x,
            y: text_area.y,
        });
        return;
    }
    let width = text_area.width as usize;
    let rows = app.editor.rows(width);
    let (cursor_row, cursor_col) = app.editor.cursor_position(width);
    let visible = text_area.height as usize;
    let first = cursor_row.saturating_sub(visible.saturating_sub(1));
    let selection = app.editor.selection();
    let cwd = app.tracker.cwd().to_string();
    let text = app.editor.text().to_string();
    let tokens = app.highlighter.tokens(&text, &cwd);
    let mut lines: Vec<Line> = rows
        .iter()
        .skip(first)
        .take(visible)
        .map(|row| styled_row(&text, row.start, row.end, &tokens, selection))
        .collect();
    // The cursor is at the end when there is a suggestion: it continues the last row.
    if let (Some(rest), Some(last)) = (app.suggestion(), lines.last_mut()) {
        let rest = rest.lines().next().unwrap_or_default();
        last.spans
            .push(Span::styled(rest.to_string(), Style::new().fg(DIM)));
    }
    frame.render_widget(Paragraph::new(lines), text_area);
    frame.set_cursor_position(Position {
        x: text_area.x + cursor_col as u16,
        y: text_area.y + (cursor_row - first) as u16,
    });
}

/// The update notice: green, and like a button under the mouse (filled) and while held (darker).
fn update_style(look: Look) -> Style {
    match look {
        Look::Normal => Style::new().fg(Color::Green).add_modifier(Modifier::BOLD),
        Look::Hover => Style::new()
            .fg(Color::Black)
            .bg(Color::Green)
            .add_modifier(Modifier::BOLD),
        Look::Pressed => Style::new()
            .fg(Color::Black)
            .bg(Color::Indexed(28))
            .add_modifier(Modifier::BOLD),
    }
}

/// Dim at rest; under the mouse it lights up and underlines (it can be clicked), and it
/// darkens while held down.
fn path_style(look: Look) -> Style {
    match look {
        Look::Pressed => Style::new()
            .fg(Color::Blue)
            .add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
        Look::Hover => Style::new()
            .fg(Color::Cyan)
            .add_modifier(Modifier::UNDERLINED),
        Look::Normal => Style::new().fg(DIM),
    }
}

/// One input row: syntax colours, on the selection colour where selected.
pub(super) fn styled_row(
    text: &str,
    start: usize,
    end: usize,
    tokens: &[Token],
    selection: Option<(usize, usize)>,
) -> Line<'static> {
    let mut cuts = vec![start, end];
    for t in tokens {
        cuts.extend(
            [t.start, t.end]
                .into_iter()
                .filter(|&c| c > start && c < end),
        );
    }
    if let Some((a, b)) = selection {
        cuts.extend([a, b].into_iter().filter(|&c| c > start && c < end));
    }
    cuts.sort_unstable();
    cuts.dedup();
    let spans = cuts
        .windows(2)
        .map(|w| {
            let (s, e) = (w[0], w[1]);
            // The innermost (last starting) token wins: a variable inside a string.
            let mut style = tokens
                .iter()
                .filter(|t| t.start <= s && e <= t.end)
                .max_by_key(|t| t.start)
                .map_or(Style::new(), |t| token_style(t.kind));
            if selection.is_some_and(|(a, b)| a <= s && e <= b) {
                style = style.bg(SELECTION);
            }
            Span::styled(text[s..e].to_string(), style)
        })
        .collect::<Vec<_>>();
    Line::from(spans)
}

/// zsh-syntax-highlighting's default colours.
pub(super) fn token_style(kind: Kind) -> Style {
    match kind {
        Kind::Command => Style::new().fg(Color::Green),
        Kind::UnknownCommand => Style::new().fg(Color::Red).add_modifier(Modifier::BOLD),
        Kind::Reserved | Kind::String | Kind::Redirect => Style::new().fg(Color::Yellow),
        Kind::Precommand => Style::new()
            .fg(Color::Green)
            .add_modifier(Modifier::UNDERLINED),
        Kind::Variable => Style::new().fg(Color::Cyan),
        Kind::Comment => Style::new().fg(DIM),
        Kind::Path => Style::new().add_modifier(Modifier::UNDERLINED),
        Kind::Glob => Style::new().fg(Color::Blue),
        Kind::Substitution => Style::new().fg(Color::Magenta),
    }
}

pub(super) fn footer(app: &App) -> String {
    if let Some(notice) = &app.notice {
        return notice.text.clone();
    }
    if !app.completions.is_empty() {
        return app.completions.join("  ");
    }
    if app.history.is_some() {
        return "↑↓ browse · ⏎ run · tab mode · esc back".into();
    }
    if app.text_selection.is_some() {
        return "ctrl+c copy the selected text · esc".into();
    }
    if app.selected.is_some() {
        return "alt+c copy output · alt+shift+c copy command · alt+r rerun · alt+e edit · esc"
            .into();
    }
    // Nothing otherwise: Enter, Shift+Enter and ↑ need no reminder.
    String::new()
}
