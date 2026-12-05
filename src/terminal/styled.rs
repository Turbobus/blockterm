//! Terminal text with its colours and attributes, independent of the emulator, so finished
//! blocks can be stored, restored and re-wrapped at any width.

use serde::{Deserialize, Serialize};

/// A colour as the terminal program asked for it. `Ansi` keeps the outer terminal's palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Col {
    Ansi(u8),
    Indexed(u8),
    Rgb(u8, u8, u8),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CellStyle {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fg: Option<Col>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bg: Option<Col>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub attrs: u8,
}

fn is_zero(v: &u8) -> bool {
    *v == 0
}

impl CellStyle {
    pub const BOLD: u8 = 1;
    pub const DIM: u8 = 1 << 1;
    pub const ITALIC: u8 = 1 << 2;
    pub const UNDERLINE: u8 = 1 << 3;
    pub const INVERSE: u8 = 1 << 4;
    pub const STRIKE: u8 = 1 << 5;

    pub fn has(&self, attr: u8) -> bool {
        self.attrs & attr != 0
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    pub text: String,
    #[serde(default, skip_serializing_if = "is_default_style")]
    pub style: CellStyle,
}

fn is_default_style(s: &CellStyle) -> bool {
    *s == CellStyle::default()
}

/// One logical line: soft-wrapped terminal rows joined back together.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StyledLine {
    pub spans: Vec<Span>,
}

/// A cell's character as it takes one column: the emulator leaves a `\t` in the cell where a
/// tab started (for copying), and control characters would draw zero columns wide.
pub fn printable(ch: char) -> char {
    if ch.is_control() { ' ' } else { ch }
}

impl StyledLine {
    /// Appends text, merging it into the last span when the style matches.
    pub fn push(&mut self, ch: char, style: CellStyle) {
        let ch = printable(ch);
        match self.spans.last_mut() {
            Some(last) if last.style == style => last.text.push(ch),
            _ => self.spans.push(Span {
                text: ch.to_string(),
                style,
            }),
        }
    }

    /// Removes trailing plain spaces (the unused rest of a terminal row).
    pub fn trim_end(&mut self) {
        while let Some(last) = self.spans.last_mut() {
            if last.style.bg.is_some() || last.style.has(CellStyle::INVERSE) {
                break;
            }
            let trimmed = last.text.trim_end_matches(' ').len();
            last.text.truncate(trimmed);
            if last.text.is_empty() {
                self.spans.pop();
            } else {
                break;
            }
        }
    }

    pub fn plain_text(&self) -> String {
        self.spans.iter().map(|s| s.text.as_str()).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.spans.iter().all(|s| s.text.is_empty())
    }
}

/// Output lines as plain text, for copying.
pub fn plain_text(lines: &[StyledLine]) -> String {
    lines
        .iter()
        .map(StyledLine::plain_text)
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_merges_equal_styles_and_trim_drops_padding() {
        let mut line = StyledLine::default();
        let red = CellStyle {
            fg: Some(Col::Ansi(1)),
            ..Default::default()
        };
        for ch in "ab".chars() {
            line.push(ch, red);
        }
        for ch in "c  ".chars() {
            line.push(ch, CellStyle::default());
        }
        line.trim_end();
        assert_eq!(line.spans.len(), 2);
        assert_eq!(line.plain_text(), "abc");
    }

    #[test]
    fn round_trips_through_json() {
        let mut line = StyledLine::default();
        line.push(
            'x',
            CellStyle {
                fg: Some(Col::Rgb(1, 2, 3)),
                bg: None,
                attrs: CellStyle::BOLD,
            },
        );
        let json = serde_json::to_string(&vec![line.clone()]).unwrap();
        let back: Vec<StyledLine> = serde_json::from_str(&json).unwrap();
        assert_eq!(back, vec![line]);
    }
}
