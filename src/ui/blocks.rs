//! The block list: finished blocks (rendered once per width), the running one, the restored divider.

use super::*;

/// A block's rows at one width.
#[derive(Clone)]
pub struct Rendered {
    pub lines: Vec<Line<'static>>,
    /// For each row: a long line goes on in the next row (it was wrapped, not broken).
    pub wraps: Vec<bool>,
}

/// Rendered rows of finished blocks, per width (output does not change once finished).
#[derive(Default)]
pub struct RenderCache {
    entries: Vec<Option<(u16, Rendered)>>,
}

impl RenderCache {
    pub fn push(&mut self) {
        self.entries.push(None);
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    fn rows(&mut self, index: usize, block: &Block, width: u16) -> &Rendered {
        if self.entries.len() <= index {
            self.entries.resize(index + 1, None);
        }
        let stale = !matches!(&self.entries[index], Some((w, _)) if *w == width);
        if stale {
            self.entries[index] = Some((width, render_block(block, width, now_ms(), false)));
        }
        &self.entries[index].as_ref().unwrap().1
    }
}

/// A block's rows as drawn now: from the cache, or the running command's live output.
pub fn block_rows(app: &mut App, block: BlockRef, width: u16) -> Rendered {
    match block {
        BlockRef::Finished(index) => app.cache.rows(index, &app.blocks[index], width).clone(),
        BlockRef::Running => match app.tracker.running() {
            Some(running) => {
                let mut block = running.clone();
                block.output = app.tracker.live_output(&app.emu, LIVE_ROWS);
                render_block(&block, width, now_ms(), true)
            }
            None => Rendered {
                lines: Vec::new(),
                wraps: Vec::new(),
            },
        },
    }
}

pub(super) fn draw_blocks(frame: &mut Frame, app: &mut App, area: Rect) {
    let width = area.width.max(1);
    let height = area.height as usize;
    let now = now_ms();
    // Rows from the bottom up, each with the block it belongs to.
    let mut rows: Vec<(Line<'static>, Option<RowRef>)> = Vec::new();
    let marked =
        |line: Line<'static>, row: RowRef| match app.text_selection.and_then(|s| s.cols_on(row)) {
            Some((from, to)) => mark(line, from, to, width),
            None => line,
        };
    let wanted = app.scroll + height;

    let mut cursor_row = None;
    if let Some(running) = app.tracker.running() {
        let mut block = running.clone();
        block.output = app.tracker.live_output(&app.emu, LIVE_ROWS);
        let lines = render_block(&block, width, now, true).lines;
        // The running program's cursor, when it waits on the same line (a password prompt).
        let cursor = app.emu.cursor();
        if cursor.column.0 > 0 && app.scroll == 0 {
            cursor_row = Some((
                lines.len().saturating_sub(2),
                cursor.column.0 % width as usize,
            ));
        }
        for (i, line) in lines.into_iter().enumerate().rev() {
            let row = RowRef {
                block: BlockRef::Running,
                row: i,
            };
            rows.push((marked(line, row), Some(row)));
        }
    }

    let mut index = app.blocks.len();
    while index > 0 && rows.len() < wanted {
        index -= 1;
        // Below the last block from the earlier run.
        if app.restored_count > 0 && index + 1 == app.restored_count {
            rows.push((restored_divider(width), None));
        }
        let selected = app.selected == Some(index);
        let block_rows = &app.cache.rows(index, &app.blocks[index], width).lines;
        // The last row is the gap before the next block: it stays unshaded.
        let gap = block_rows.len().saturating_sub(1);
        for (i, line) in block_rows.iter().enumerate().rev() {
            let line = if selected && i < gap {
                shade(line.clone(), width)
            } else {
                line.clone()
            };
            let row = RowRef {
                block: BlockRef::Finished(index),
                row: i,
            };
            rows.push((marked(line, row), Some(row)));
        }
    }
    let exhausted = index == 0;
    if exhausted {
        app.scroll = app.scroll.min(rows.len().saturating_sub(height));
    }
    let start = app.scroll.min(rows.len());
    let end = (start + height).min(rows.len());
    let visible: Vec<_> = rows[start..end].iter().rev().cloned().collect();

    app.layout.block_rows = visible.iter().map(|(_, b)| *b).collect();
    let lines: Vec<Line> = visible.into_iter().map(|(l, _)| l).collect();
    let drawn = lines.len();
    frame.render_widget(Paragraph::new(lines), area);

    if let Some((from_bottom, col)) = cursor_row
        && app.tracker.state() == ShellState::Running
        && from_bottom < drawn
    {
        let y = area.y + (drawn - 1 - from_bottom) as u16;
        frame.set_cursor_position(Position {
            x: area.x + col as u16,
            y,
        });
    }
}

/// `live`: the command running now. A saved block that never finished was cut off (blockterm
/// or the machine stopped while it ran).
pub(super) fn render_block(block: &Block, width: u16, now: i64, live: bool) -> Rendered {
    let mut out = Vec::new();
    let mut wraps = Vec::new();
    let running = live && block.finished_at.is_none();
    let interrupted = !live && block.finished_at.is_none();
    let mut meta = vec![Span::styled(tilde(&block.cwd), Style::new().fg(DIM))];
    if let Some(branch) = &block.git_branch {
        meta.push(Span::styled(format!("  {branch}"), Style::new().fg(DIM)));
    }
    let duration = fmt_duration(block.duration_ms(now));
    if running {
        meta.push(Span::styled(
            format!(" · running {duration}"),
            Style::new().fg(RUNNING),
        ));
    } else if interrupted {
        meta.push(Span::styled(" · interrupted", Style::new().fg(DIM)));
    } else {
        meta.push(Span::styled(format!(" · {duration}"), Style::new().fg(DIM)));
    }
    if block.failed() {
        meta.push(Span::styled(
            format!(" · exit {}", block.exit_code.unwrap_or_default()),
            Style::new().fg(FAILED),
        ));
    }
    let command_style = Style::new().add_modifier(Modifier::BOLD);
    let mut command_lines = block.command.lines();
    let first = command_lines.next().unwrap_or_default();
    out.push(header(first, command_style, meta, width));
    for line in command_lines {
        out.push(Line::from(Span::styled(line.to_string(), command_style)));
    }
    if block.output_dropped {
        out.push(Line::from(Span::styled(
            "output removed to save space",
            Style::new().fg(DIM).add_modifier(Modifier::ITALIC),
        )));
    }
    if block.truncated {
        out.push(Line::from(Span::styled(
            "… earlier output was not kept",
            Style::new().fg(DIM).add_modifier(Modifier::ITALIC),
        )));
    }
    wraps.resize(out.len(), false);
    for line in &block.output {
        let rows = wrap(line, width);
        wraps.extend((1..rows.len()).map(|_| true));
        wraps.push(false);
        out.extend(rows);
    }
    out.push(Line::default());
    wraps.push(false);
    Rendered { lines: out, wraps }
}

/// Command on the left, details right-aligned on the same row.
pub(super) fn header(
    command: &str,
    style: Style,
    meta: Vec<Span<'static>>,
    width: u16,
) -> Line<'static> {
    let width = width as usize;
    let meta_width: usize = meta.iter().map(|s| s.content.width()).sum();
    let room = width.saturating_sub(meta_width + 2);
    let command = truncate(command, room.max(8));
    let gap = width.saturating_sub(command.width() + meta_width).max(1);
    let mut spans = vec![Span::styled(command, style), Span::raw(" ".repeat(gap))];
    if command_fits(width, meta_width) {
        spans.extend(meta);
    }
    Line::from(spans)
}

pub(super) fn command_fits(width: usize, meta_width: usize) -> bool {
    width > meta_width + 10
}

/// A selected block's row: shaded across the whole width, not only under its text.
fn shade(mut line: Line<'static>, width: u16) -> Line<'static> {
    let fill = (width as usize).saturating_sub(line.width());
    if fill > 0 {
        line.spans.push(Span::raw(" ".repeat(fill)));
    }
    line.patch_style(Style::new().bg(SHADE))
}

/// Text selected with the mouse: columns `from..to` of the row get the selection background,
/// also past the end of the text (to the right edge when the selection goes on below).
fn mark(line: Line<'static>, from: usize, to: usize, width: u16) -> Line<'static> {
    let Line {
        spans: old,
        style,
        alignment,
    } = line;
    let mut spans = Vec::new();
    let mut col = 0;
    for span in old {
        let mut chunk = String::new();
        let mut inside = false;
        for ch in span.content.chars() {
            let now_inside = col >= from && col < to;
            if now_inside != inside && !chunk.is_empty() {
                spans.push(piece(std::mem::take(&mut chunk), span.style, inside));
            }
            inside = now_inside;
            chunk.push(ch);
            col += ch.width().unwrap_or(0);
        }
        if !chunk.is_empty() {
            spans.push(piece(chunk, span.style, inside));
        }
    }
    let end = to.min(width as usize);
    if col < end {
        let start = col.max(from);
        if start > col {
            spans.push(Span::raw(" ".repeat(start - col)));
        }
        spans.push(Span::styled(
            " ".repeat(end - start),
            Style::new().bg(SELECTION),
        ));
    }
    Line {
        spans,
        style,
        alignment,
    }
}

fn piece(text: String, style: Style, selected: bool) -> Span<'static> {
    let style = if selected { style.bg(SELECTION) } else { style };
    Span::styled(text, style)
}

pub(super) fn restored_divider(width: u16) -> Line<'static> {
    let label = " restored session ";
    let side = (width as usize).saturating_sub(label.len()) / 2;
    Line::from(Span::styled(
        format!("{}{label}{}", "─".repeat(side), "─".repeat(side)),
        Style::new().fg(DIM),
    ))
}

/// Splits a logical line into rows of `width` columns.
pub(super) fn wrap(line: &StyledLine, width: u16) -> Vec<Line<'static>> {
    let width = width.max(1) as usize;
    let mut rows = Vec::new();
    let mut row: Vec<Span<'static>> = Vec::new();
    let mut used = 0;
    for span in &line.spans {
        let style = to_style(span.style);
        let mut chunk = String::new();
        // Blocks saved before tabs were turned into spaces still have them.
        for ch in span.text.chars().map(printable) {
            let w = ch.width().unwrap_or(0);
            if used + w > width && used > 0 {
                if !chunk.is_empty() {
                    row.push(Span::styled(std::mem::take(&mut chunk), style));
                }
                rows.push(Line::from(std::mem::take(&mut row)));
                used = 0;
            }
            chunk.push(ch);
            used += w;
        }
        if !chunk.is_empty() {
            row.push(Span::styled(chunk, style));
        }
    }
    rows.push(Line::from(row));
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_styled_lines_at_width() {
        let mut line = StyledLine::default();
        for ch in "abcdefgh".chars() {
            line.push(ch, CellStyle::default());
        }
        let rows = wrap(&line, 3);
        let mut tabbed = StyledLine::default();
        tabbed.spans.push(crate::terminal::styled::Span {
            text: "a\tb".into(),
            style: CellStyle::default(),
        });
        assert_eq!(
            wrap(&tabbed, 10)[0].width(),
            3,
            "a saved tab takes one column"
        );
        let text: Vec<String> = rows
            .iter()
            .map(|r| r.spans.iter().map(|s| s.content.to_string()).collect())
            .collect();
        assert_eq!(text, vec!["abc", "def", "gh"]);
    }
}
