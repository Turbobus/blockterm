//! Finds the shell's block markers (OSC 133 and OSC 7) in the raw output stream.
//!
//! The emulator ignores these sequences, so the stream is split at each marker: the bytes up to
//! and including it go to the emulator first, then the marker is handled. That way the emulator's
//! cursor is exactly where the marker was printed.

/// A marker printed by blockterm's shell integration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Marker {
    /// OSC 133;A: the prompt starts.
    PromptStart,
    /// OSC 133;B: the prompt ends; the shell waits for a command.
    PromptEnd,
    /// OSC 133;C: the command starts; its output follows.
    CommandStart,
    /// OSC 133;D[;exit]: the command finished.
    CommandEnd(Option<i32>),
    /// OSC 7;file://host/path: the shell's working directory.
    Cwd(String),
    /// A sequence meant for the outer terminal, passed on unchanged: agent status (OSC 7501,
    /// which Herdr shows), desktop notifications (OSC 9, 99, 777) and progress (OSC 9;4).
    Forward(Vec<u8>),
    /// OSC 0/2: the program sets its window title.
    Title(String),
    /// OSC 7577: a program says how to start it again after a restart (body after `7577;`).
    Resume(Vec<u8>),
    /// OSC 7501;? : a program asks whether the terminal shows agent status (Claude Code asks
    /// before it reports anything).
    StatusQuery,
}

/// A piece of output: bytes for the emulator, followed by the marker they end with, if any.
#[derive(Debug, PartialEq, Eq)]
pub struct Piece {
    pub bytes: Vec<u8>,
    pub marker: Option<Marker>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Ground,
    Escape,
    Osc,
    OscEscape,
}

/// Longest OSC body kept; longer ones (images, clipboard data) are not markers.
const MAX_BODY: usize = 4096;

/// Split-safe: a marker may arrive across several reads.
#[derive(Debug)]
pub struct Scanner {
    state: State,
    body: Vec<u8>,
    overflow: bool,
}

impl Default for Scanner {
    fn default() -> Self {
        Self {
            state: State::Ground,
            body: Vec::new(),
            overflow: false,
        }
    }
}

impl Scanner {
    pub fn feed(&mut self, input: &[u8]) -> Vec<Piece> {
        let mut pieces = Vec::new();
        let mut start = 0;
        for (i, &byte) in input.iter().enumerate() {
            let finished = self.step(byte);
            if let Some(marker) = finished {
                pieces.push(Piece {
                    bytes: input[start..=i].to_vec(),
                    marker: Some(marker),
                });
                start = i + 1;
            }
        }
        if start < input.len() {
            pieces.push(Piece {
                bytes: input[start..].to_vec(),
                marker: None,
            });
        }
        pieces
    }

    /// Advances by one byte; returns a marker when an OSC sequence ends with one.
    fn step(&mut self, byte: u8) -> Option<Marker> {
        match self.state {
            State::Ground => {
                if byte == 0x1b {
                    self.state = State::Escape;
                }
                None
            }
            State::Escape => {
                if byte == b']' {
                    self.state = State::Osc;
                    self.body.clear();
                    self.overflow = false;
                } else {
                    self.state = if byte == 0x1b {
                        State::Escape
                    } else {
                        State::Ground
                    };
                }
                None
            }
            State::Osc => match byte {
                0x07 => self.finish(),
                0x1b => {
                    self.state = State::OscEscape;
                    None
                }
                0x18 | 0x1a => {
                    self.state = State::Ground;
                    None
                }
                _ => {
                    if self.body.len() < MAX_BODY {
                        self.body.push(byte);
                    } else {
                        self.overflow = true;
                    }
                    None
                }
            },
            State::OscEscape => {
                if byte == b'\\' {
                    self.finish()
                } else {
                    // An escape inside an OSC aborts it and starts a new sequence.
                    self.state = State::Escape;
                    self.step(byte)
                }
            }
        }
    }

    fn finish(&mut self) -> Option<Marker> {
        self.state = State::Ground;
        if self.overflow {
            return None;
        }
        parse(&self.body)
    }
}

fn parse(body: &[u8]) -> Option<Marker> {
    if let Some(report) = body.strip_prefix(b"7577;") {
        return Some(Marker::Resume(report.to_vec()));
    }
    if body == b"7501;?" {
        return Some(Marker::StatusQuery);
    }
    if is_for_outer_terminal(body) {
        let mut sequence = b"\x1b]".to_vec();
        sequence.extend_from_slice(body);
        sequence.extend_from_slice(b"\x1b\\");
        return Some(Marker::Forward(sequence));
    }
    let text = std::str::from_utf8(body).ok()?;
    if let Some(title) = text.strip_prefix("0;").or_else(|| text.strip_prefix("2;")) {
        return Some(Marker::Title(title.to_string()));
    }
    if let Some(rest) = text.strip_prefix("133;") {
        let mut parts = rest.split(';');
        return match parts.next()? {
            "A" => Some(Marker::PromptStart),
            "B" => Some(Marker::PromptEnd),
            "C" => Some(Marker::CommandStart),
            "D" => Some(Marker::CommandEnd(
                parts.next().and_then(|c| c.parse().ok()),
            )),
            _ => None,
        };
    }
    if let Some(url) = text.strip_prefix("7;") {
        let path = url.strip_prefix("file://")?;
        let path = percent_decode(&path[path.find('/')?..]);
        return Some(Marker::Cwd(windows_drive_path(path)));
    }
    None
}

/// `file://host/C:/Users/x` names `C:\\Users\\x`: Windows paths have a drive, not a leading `/`.
fn windows_drive_path(path: String) -> String {
    let b = path.as_bytes();
    if b.len() >= 3 && b[0] == b'/' && b[1].is_ascii_alphabetic() && b[2] == b':' {
        path[1..].replace('/', "\\")
    } else {
        path
    }
}

/// Sequences any agent may send for the terminal around it. Queries (which need an answer
/// from that terminal) are not among them: the answer could not reach the program.
fn is_for_outer_terminal(body: &[u8]) -> bool {
    let is_query = body.windows(4).any(|w| w == b"p=?;") || body.ends_with(b";?");
    !is_query
        && (body.starts_with(b"7501;")
            || body.starts_with(b"9;")
            || body.starts_with(b"99;")
            || body.starts_with(b"777;notify;"))
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 3 <= bytes.len()
            && let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16)
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_unix_and_windows_folder_reports() {
        assert_eq!(
            parse(b"7;file://host/home/j%20o"),
            Some(Marker::Cwd("/home/j o".into()))
        );
        assert_eq!(
            parse(b"7;file://PC/C:/Users/Joel"),
            Some(Marker::Cwd("C:\\Users\\Joel".into()))
        );
    }

    fn markers(chunks: &[&[u8]]) -> (Vec<Marker>, Vec<u8>) {
        let mut scanner = Scanner::default();
        let mut found = Vec::new();
        let mut bytes = Vec::new();
        for chunk in chunks {
            for piece in scanner.feed(chunk) {
                bytes.extend(piece.bytes);
                found.extend(piece.marker);
            }
        }
        (found, bytes)
    }

    #[test]
    fn finds_markers_with_both_terminators_and_passes_bytes_through() {
        let input = b"out\x1b]133;C\x07more\x1b]133;D;2\x1b\\\x1b]7;file://box/home/j%20o\x07";
        let (found, bytes) = markers(&[input]);
        assert_eq!(
            found,
            vec![
                Marker::CommandStart,
                Marker::CommandEnd(Some(2)),
                Marker::Cwd("/home/j o".into())
            ]
        );
        assert_eq!(bytes, input.to_vec());
    }

    #[test]
    fn markers_split_across_reads_are_found_once() {
        let input: &[u8] = b"a\x1b]133;A\x07b\x1b]133;B\x07";
        for split in 0..=input.len() {
            let (found, _) = markers(&[&input[..split], &input[split..]]);
            assert_eq!(
                found,
                vec![Marker::PromptStart, Marker::PromptEnd],
                "split at {split}"
            );
        }
    }

    #[test]
    fn ignores_other_sequences_and_missing_exit_codes() {
        let (found, _) = markers(&[b"\x1b]1;icon\x07\x1b[31mred\x1b]133;D\x07\x1b]133;Z\x07"]);
        assert_eq!(found, vec![Marker::CommandEnd(None)]);
    }

    #[test]
    fn agent_status_is_passed_on_whole() {
        let (found, _) = markers(&[b"\x1b]7501;state=working:app=claude-code\x07"]);
        assert_eq!(
            found,
            vec![Marker::Forward(
                b"\x1b]7501;state=working:app=claude-code\x1b\\".to_vec()
            )]
        );
    }

    #[test]
    fn notifications_and_titles_but_not_queries() {
        let (found, _) = markers(&[
            b"\x1b]9;done\x07\x1b]99;i=1:p=?;\x07\x1b]2;OpenCode\x07\x1b]777;notify;t;b\x07",
        ]);
        assert_eq!(
            found,
            vec![
                Marker::Forward(b"\x1b]9;done\x1b\\".to_vec()),
                Marker::Title("OpenCode".into()),
                Marker::Forward(b"\x1b]777;notify;t;b\x1b\\".to_vec()),
            ]
        );
    }

    #[test]
    fn piece_ends_right_after_its_marker() {
        let pieces = Scanner::default().feed(b"x\x1b]133;C\x07y");
        assert_eq!(pieces[0].bytes, b"x\x1b]133;C\x07".to_vec());
        assert_eq!(pieces[1].bytes, b"y".to_vec());
        assert_eq!(pieces[1].marker, None);
    }
}
