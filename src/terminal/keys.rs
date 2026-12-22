//! Turns keys and mouse events from the outer terminal into the bytes a program in the inner
//! terminal expects (xterm encoding), for running commands and full-screen programs.

use alacritty_terminal::term::TermMode;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

pub fn encode_key(key: KeyEvent, mode: TermMode) -> Vec<u8> {
    let m = key.modifiers;
    let ctrl = m.contains(KeyModifiers::CONTROL);
    let alt = m.contains(KeyModifiers::ALT);
    let shift = m.contains(KeyModifiers::SHIFT);
    let app_cursor = mode.contains(TermMode::APP_CURSOR);
    // xterm's modifier parameter: 1 + shift + 2*alt + 4*ctrl.
    let param = 1 + shift as u8 + 2 * alt as u8 + 4 * ctrl as u8;

    let disambiguate = mode.contains(TermMode::DISAMBIGUATE_ESC_CODES);
    let report_all = mode.contains(TermMode::REPORT_ALL_KEYS_AS_ESC);
    if (disambiguate || report_all)
        && let Some(bytes) = encode_kitty_key(key.code, ctrl, alt, shift, param, report_all)
    {
        return bytes;
    }

    let csi_letter = |letter: char| -> Vec<u8> {
        if param > 1 {
            format!("\x1b[1;{param}{letter}").into_bytes()
        } else if app_cursor {
            format!("\x1bO{letter}").into_bytes()
        } else {
            format!("\x1b[{letter}").into_bytes()
        }
    };
    let csi_tilde = |n: u8| -> Vec<u8> {
        if param > 1 {
            format!("\x1b[{n};{param}~").into_bytes()
        } else {
            format!("\x1b[{n}~").into_bytes()
        }
    };

    let mut bytes = match key.code {
        KeyCode::Char(c) => {
            if ctrl {
                match ctrl_byte(c) {
                    Some(b) => vec![b],
                    None => c.to_string().into_bytes(),
                }
            } else {
                c.to_string().into_bytes()
            }
        }
        KeyCode::Enter => vec![b'\r'],
        KeyCode::Tab => vec![b'\t'],
        KeyCode::BackTab => b"\x1b[Z".to_vec(),
        KeyCode::Backspace => {
            if ctrl {
                vec![0x08]
            } else {
                vec![0x7f]
            }
        }
        KeyCode::Esc => vec![0x1b],
        KeyCode::Up => csi_letter('A'),
        KeyCode::Down => csi_letter('B'),
        KeyCode::Right => csi_letter('C'),
        KeyCode::Left => csi_letter('D'),
        KeyCode::Home => csi_letter('H'),
        KeyCode::End => csi_letter('F'),
        KeyCode::Insert => csi_tilde(2),
        KeyCode::Delete => csi_tilde(3),
        KeyCode::PageUp => csi_tilde(5),
        KeyCode::PageDown => csi_tilde(6),
        KeyCode::F(n) => match n {
            1..=4 => {
                let letter = (b'P' + n - 1) as char;
                if param > 1 {
                    format!("\x1b[1;{param}{letter}").into_bytes()
                } else {
                    format!("\x1bO{letter}").into_bytes()
                }
            }
            5 => csi_tilde(15),
            6..=10 => csi_tilde(11 + n),
            11 | 12 => csi_tilde(12 + n),
            _ => Vec::new(),
        },
        _ => Vec::new(),
    };
    // Alt prefixes plain keys with Escape; arrows and the like carry it in `param`.
    if alt
        && matches!(
            key.code,
            KeyCode::Char(_) | KeyCode::Enter | KeyCode::Backspace
        )
    {
        bytes.insert(0, 0x1b);
    }
    bytes
}

fn csi_u(codepoint: u32, param: u8) -> Vec<u8> {
    if param > 1 {
        format!("\x1b[{codepoint};{param}u").into_bytes()
    } else {
        format!("\x1b[{codepoint}u").into_bytes()
    }
}

fn encode_kitty_key(
    code: KeyCode,
    ctrl: bool,
    alt: bool,
    shift: bool,
    param: u8,
    report_all: bool,
) -> Option<Vec<u8>> {
    match code {
        KeyCode::Enter => Some(if param > 1 || report_all {
            csi_u(13, param)
        } else {
            vec![b'\r']
        }),
        KeyCode::Tab => Some(if param > 1 || report_all {
            csi_u(9, param)
        } else {
            vec![b'\t']
        }),
        KeyCode::BackTab => {
            let p = 1 + 1 + 2 * alt as u8 + 4 * ctrl as u8;
            Some(csi_u(9, p))
        }
        KeyCode::Backspace => Some(if param > 1 || report_all {
            csi_u(127, param)
        } else {
            vec![0x7f]
        }),
        KeyCode::Esc => Some(csi_u(27, param)),
        KeyCode::Char(c) if cfg!(windows) && ctrl && alt => Some(c.to_string().into_bytes()),
        KeyCode::Char(c) if ctrl || alt || report_all => {
            let (ch, eff_shift) = if c.is_uppercase() {
                (c.to_lowercase().next().unwrap_or(c), true)
            } else {
                (c, shift)
            };
            let p = 1 + eff_shift as u8 + 2 * alt as u8 + 4 * ctrl as u8;
            Some(csi_u(ch as u32, p))
        }
        _ => None,
    }
}

fn ctrl_byte(c: char) -> Option<u8> {
    match c {
        'a'..='z' => Some(c as u8 - b'a' + 1),
        'A'..='Z' => Some(c as u8 - b'A' + 1),
        ' ' | '@' | '2' => Some(0),
        '[' | '3' => Some(0x1b),
        '\\' | '4' => Some(0x1c),
        ']' | '5' => Some(0x1d),
        '^' | '6' => Some(0x1e),
        '_' | '-' | '7' => Some(0x1f),
        '?' | '8' => Some(0x7f),
        _ => None,
    }
}

/// Mouse events for a program that asked for them (SGR encoding), relative to its screen.
pub fn encode_mouse(event: MouseEvent, mode: TermMode) -> Option<Vec<u8>> {
    if !mode.intersects(TermMode::MOUSE_MODE) {
        return None;
    }
    let (button, release) = match event.kind {
        MouseEventKind::Down(b) => (button_code(b), false),
        MouseEventKind::Up(b) => (button_code(b), true),
        MouseEventKind::Drag(b)
            if mode.intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION) =>
        {
            (button_code(b) + 32, false)
        }
        MouseEventKind::Moved if mode.contains(TermMode::MOUSE_MOTION) => (35, false),
        MouseEventKind::ScrollUp => (64, false),
        MouseEventKind::ScrollDown => (65, false),
        _ => return None,
    };
    let mut code = button;
    if event.modifiers.contains(KeyModifiers::SHIFT) {
        code += 4;
    }
    if event.modifiers.contains(KeyModifiers::ALT) {
        code += 8;
    }
    if event.modifiers.contains(KeyModifiers::CONTROL) {
        code += 16;
    }
    let (x, y) = (event.column + 1, event.row + 1);
    let end = if release { 'm' } else { 'M' };
    Some(format!("\x1b[<{code};{x};{y}{end}").into_bytes())
}

fn button_code(b: MouseButton) -> u8 {
    match b {
        MouseButton::Left => 0,
        MouseButton::Middle => 1,
        MouseButton::Right => 2,
    }
}

/// Text pasted into a program: bracketed when it asked for that.
pub fn encode_paste(text: &str, mode: TermMode) -> Vec<u8> {
    if mode.contains(TermMode::BRACKETED_PASTE) {
        format!("\x1b[200~{}\x1b[201~", text.replace('\x1b', "")).into_bytes()
    } else {
        text.replace("\r\n", "\r").replace('\n', "\r").into_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyEventKind, KeyEventState};

    fn key(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
        KeyEvent {
            code,
            modifiers,
            kind: KeyEventKind::Press,
            state: KeyEventState::NONE,
        }
    }

    #[test]
    fn encodes_common_keys() {
        let none = TermMode::empty();
        assert_eq!(
            encode_key(key(KeyCode::Char('c'), KeyModifiers::CONTROL), none),
            vec![3]
        );
        assert_eq!(
            encode_key(key(KeyCode::Char('x'), KeyModifiers::ALT), none),
            b"\x1bx".to_vec()
        );
        assert_eq!(
            encode_key(key(KeyCode::Up, KeyModifiers::NONE), none),
            b"\x1b[A".to_vec()
        );
        assert_eq!(
            encode_key(key(KeyCode::Up, KeyModifiers::NONE), TermMode::APP_CURSOR),
            b"\x1bOA".to_vec()
        );
        assert_eq!(
            encode_key(key(KeyCode::Left, KeyModifiers::CONTROL), none),
            b"\x1b[1;5D".to_vec()
        );
        assert_eq!(
            encode_key(key(KeyCode::F(5), KeyModifiers::NONE), none),
            b"\x1b[15~".to_vec()
        );
    }

    #[test]
    fn encodes_kitty_keyboard_protocol_keys() {
        let disambiguate = TermMode::DISAMBIGUATE_ESC_CODES;
        let report_all = TermMode::DISAMBIGUATE_ESC_CODES | TermMode::REPORT_ALL_KEYS_AS_ESC;

        assert_eq!(
            encode_key(key(KeyCode::Enter, KeyModifiers::NONE), disambiguate),
            b"\r".to_vec()
        );
        assert_eq!(
            encode_key(key(KeyCode::Enter, KeyModifiers::SHIFT), disambiguate),
            b"\x1b[13;2u".to_vec()
        );
        assert_eq!(
            encode_key(key(KeyCode::Enter, KeyModifiers::ALT), disambiguate),
            b"\x1b[13;3u".to_vec()
        );
        assert_eq!(
            encode_key(key(KeyCode::Enter, KeyModifiers::CONTROL), disambiguate),
            b"\x1b[13;5u".to_vec()
        );
        assert_eq!(
            encode_key(key(KeyCode::Enter, KeyModifiers::NONE), report_all),
            b"\x1b[13u".to_vec()
        );
        assert_eq!(
            encode_key(key(KeyCode::Esc, KeyModifiers::NONE), disambiguate),
            b"\x1b[27u".to_vec()
        );
        assert_eq!(
            encode_key(key(KeyCode::BackTab, KeyModifiers::SHIFT), disambiguate),
            b"\x1b[9;2u".to_vec()
        );
        assert_eq!(
            encode_key(key(KeyCode::Backspace, KeyModifiers::CONTROL), disambiguate),
            b"\x1b[127;5u".to_vec()
        );
        assert_eq!(
            encode_key(key(KeyCode::Char('c'), KeyModifiers::CONTROL), disambiguate),
            b"\x1b[99;5u".to_vec()
        );
        assert_eq!(
            encode_key(
                key(KeyCode::Char('C'), KeyModifiers::CONTROL | KeyModifiers::SHIFT),
                disambiguate,
            ),
            b"\x1b[99;6u".to_vec()
        );
        assert_eq!(
            encode_key(key(KeyCode::Char('A'), KeyModifiers::SHIFT), disambiguate),
            b"A".to_vec()
        );
        assert_eq!(
            encode_key(key(KeyCode::Char('A'), KeyModifiers::SHIFT), report_all),
            b"\x1b[97;2u".to_vec()
        );
    }

    #[test]
    fn mouse_only_when_asked_for() {
        let ev = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 4,
            row: 2,
            modifiers: KeyModifiers::NONE,
        };
        assert_eq!(encode_mouse(ev, TermMode::empty()), None);
        assert_eq!(
            encode_mouse(ev, TermMode::MOUSE_REPORT_CLICK | TermMode::SGR_MOUSE),
            Some(b"\x1b[<0;5;3M".to_vec())
        );
    }
}
