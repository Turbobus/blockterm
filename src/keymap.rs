//! Key bindings: which key does what, per context. The defaults are below; a `keys.json` in
//! blockterm's config folder changes them:
//!
//! ```json
//! { "input": { "ctrl-y": "redo", "ctrl-shift-z": null }, "block": { "alt-y": "copy-output" } }
//! ```
//!
//! Keys are written like Herdr's: modifiers (`ctrl`, `alt`, `shift`) and a key joined with `-`
//! (`ctrl-shift-z`, `alt-enter`, `pageup`, `f2`, `ctrl--`). `null` removes a default binding.
//! `blockterm keys` lists every binding.

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde::Deserialize;

/// Where a key is pressed; each has its own bindings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Context {
    /// The input box (and keys that work from it, like opening the folder picker).
    Input,
    /// A block is selected (clicked).
    Block,
    /// The history list is open.
    History,
    /// The folder picker's tree has focus.
    Folders,
    /// The folder picker's path field has focus.
    Path,
}

impl Context {
    const ALL: [Self; 5] = [
        Self::Input,
        Self::Block,
        Self::History,
        Self::Folders,
        Self::Path,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Input => "input",
            Self::Block => "block",
            Self::History => "history",
            Self::Folders => "folders",
            Self::Path => "path",
        }
    }
}

macro_rules! actions {
    ($($variant:ident = $name:literal: $about:literal,)*) => {
        /// Everything a key can do.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Action {
            $(#[doc = $about] $variant,)*
        }

        impl Action {
            pub fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $name,)*
                }
            }

            pub fn about(self) -> &'static str {
                match self {
                    $(Self::$variant => $about,)*
                }
            }

            fn from_name(name: &str) -> Option<Self> {
                match name {
                    $($name => Some(Self::$variant),)*
                    _ => None,
                }
            }
        }
    };
}

actions! {
    Run = "run": "run the command (history: run the chosen one; folders: change to the folder)",
    Newline = "newline": "start a new line",
    Complete = "complete": "complete a file or folder name",
    Left = "left": "move left",
    Right = "right": "move right; at the end, take the suggestion",
    Up = "up": "move up; on the first line, open history (lists: the one above)",
    Down = "down": "move down (lists: the one below)",
    WordLeft = "word-left": "move a word left",
    WordRight = "word-right": "move a word right; at the end, take a word of the suggestion",
    LineStart = "line-start": "go to the start of the line (lists: the first one)",
    LineEnd = "line-end": "go to the end of the line; at the end, take the suggestion (lists: the last one)",
    SelectLeft = "select-left": "select left",
    SelectRight = "select-right": "select right",
    SelectUp = "select-up": "select up",
    SelectDown = "select-down": "select down",
    SelectWordLeft = "select-word-left": "select a word left",
    SelectWordRight = "select-word-right": "select a word right",
    SelectLineStart = "select-line-start": "select to the start of the line",
    SelectLineEnd = "select-line-end": "select to the end of the line",
    SelectAll = "select-all": "select everything",
    Copy = "copy": "copy the selection; without one, clear the line",
    Cut = "cut": "cut the selection",
    Paste = "paste": "paste",
    Undo = "undo": "undo",
    Redo = "redo": "redo",
    DeleteBack = "delete-back": "delete the character before the cursor",
    DeleteForward = "delete-forward": "delete the character after the cursor",
    DeleteWordBack = "delete-word-back": "delete the word before the cursor",
    DeleteWordForward = "delete-word-forward": "delete the word after the cursor",
    ClearLine = "clear-line": "clear the line (history: the search)",
    ClearBlocks = "clear-blocks": "clear the blocks, also from the saved session",
    Exit = "exit": "on an empty line, pressed twice: end the shell and the session",
    Folders = "folders": "open the folder picker",
    ScrollUp = "scroll-up": "scroll the blocks up a page (lists: a page up)",
    ScrollDown = "scroll-down": "scroll the blocks down a page (lists: a page down)",
    Cancel = "cancel": "clear the selection; close the list or picker",
    CopyOutput = "copy-output": "copy the selected block's output",
    CopyCommand = "copy-command": "copy the selected block's command",
    Rerun = "rerun": "run the selected block's command again",
    Edit = "edit": "put the selected block's command in the input box",
    NextMode = "next-mode": "search history somewhere else (everywhere, session, folder, project)",
    Open = "open": "open a folder, or step into an open one",
    Close = "close": "close a folder, or step out to its parent",
    Toggle = "toggle": "open or close a folder",
    SwitchFocus = "switch-focus": "move between the path field and the tree",
    ToggleHidden = "toggle-hidden": "show or hide hidden files",
}

/// The default bindings, per context.
const DEFAULTS: &[(Context, &[(&str, Action)])] = {
    use Action::*;
    &[
        (
            Context::Input,
            &[
                ("enter", Run),
                ("shift-enter", Newline),
                ("alt-enter", Newline),
                ("tab", Complete),
                ("left", Left),
                ("right", Right),
                ("up", Up),
                ("down", Down),
                ("ctrl-left", WordLeft),
                ("ctrl-right", WordRight),
                // Option+←/→ on macOS; Emacs keys, which some terminals send for Ctrl+←/→
                // (Herdr does).
                ("alt-left", WordLeft),
                ("alt-right", WordRight),
                ("alt-b", WordLeft),
                ("alt-f", WordRight),
                ("home", LineStart),
                ("end", LineEnd),
                ("shift-left", SelectLeft),
                ("shift-right", SelectRight),
                ("shift-up", SelectUp),
                ("shift-down", SelectDown),
                ("ctrl-shift-left", SelectWordLeft),
                ("ctrl-shift-right", SelectWordRight),
                ("alt-shift-left", SelectWordLeft),
                ("alt-shift-right", SelectWordRight),
                ("alt-shift-b", SelectWordLeft),
                ("alt-shift-f", SelectWordRight),
                ("shift-home", SelectLineStart),
                ("shift-end", SelectLineEnd),
                ("ctrl-a", SelectAll),
                ("ctrl-c", Copy),
                ("ctrl-x", Cut),
                ("ctrl-v", Paste),
                ("ctrl-z", Undo),
                // Ctrl+_ (sent as Ctrl+7 or Ctrl+/) is undo in emacs and zsh; Herdr sends it
                // for Ctrl+Z.
                ("ctrl-_", Undo),
                ("ctrl-7", Undo),
                ("ctrl-/", Undo),
                ("ctrl-shift-z", Redo),
                ("backspace", DeleteBack),
                ("delete", DeleteForward),
                ("ctrl-backspace", DeleteWordBack),
                ("alt-backspace", DeleteWordBack),
                ("ctrl-w", DeleteWordBack),
                ("ctrl-h", DeleteWordBack),
                ("ctrl-delete", DeleteWordForward),
                ("alt-d", DeleteWordForward),
                ("ctrl-u", ClearLine),
                ("ctrl-l", ClearBlocks),
                ("ctrl-d", Exit),
                ("ctrl-o", Folders),
                ("pageup", ScrollUp),
                ("pagedown", ScrollDown),
                ("esc", Cancel),
            ],
        ),
        (
            Context::Block,
            &[
                ("alt-c", CopyOutput),
                ("alt-shift-c", CopyCommand),
                ("alt-r", Rerun),
                ("alt-e", Edit),
                ("esc", Cancel),
            ],
        ),
        (
            Context::History,
            &[
                ("enter", Run),
                ("up", Up),
                ("down", Down),
                ("pageup", ScrollUp),
                ("pagedown", ScrollDown),
                ("tab", NextMode),
                ("esc", Cancel),
                ("backspace", DeleteBack),
                ("ctrl-backspace", DeleteWordBack),
                ("alt-backspace", DeleteWordBack),
                ("ctrl-w", DeleteWordBack),
                ("ctrl-h", DeleteWordBack),
                ("ctrl-u", ClearLine),
            ],
        ),
        (
            Context::Folders,
            &[
                ("enter", Run),
                ("esc", Cancel),
                ("tab", SwitchFocus),
                ("shift-tab", SwitchFocus),
                ("ctrl-h", ToggleHidden),
                ("up", Up),
                ("down", Down),
                ("pageup", ScrollUp),
                ("pagedown", ScrollDown),
                ("home", LineStart),
                ("end", LineEnd),
                ("right", Open),
                ("left", Close),
                ("backspace", Close),
                ("space", Toggle),
            ],
        ),
        (
            Context::Path,
            &[
                ("enter", Run),
                ("esc", Cancel),
                ("tab", SwitchFocus),
                ("shift-tab", SwitchFocus),
                ("ctrl-h", ToggleHidden),
                ("up", Up),
                ("down", Down),
                ("left", Left),
                ("right", Right),
                ("ctrl-left", WordLeft),
                ("ctrl-right", WordRight),
                ("alt-left", WordLeft),
                ("alt-right", WordRight),
                ("home", LineStart),
                ("end", LineEnd),
                ("shift-left", SelectLeft),
                ("shift-right", SelectRight),
                ("ctrl-shift-left", SelectWordLeft),
                ("ctrl-shift-right", SelectWordRight),
                ("alt-shift-left", SelectWordLeft),
                ("alt-shift-right", SelectWordRight),
                ("shift-home", SelectLineStart),
                ("shift-end", SelectLineEnd),
                ("ctrl-a", SelectAll),
                ("ctrl-z", Undo),
                ("ctrl-_", Undo),
                ("ctrl-7", Undo),
                ("ctrl-/", Undo),
                ("ctrl-shift-z", Redo),
                ("backspace", DeleteBack),
                ("delete", DeleteForward),
                ("ctrl-backspace", DeleteWordBack),
                ("ctrl-w", DeleteWordBack),
                ("ctrl-u", ClearLine),
            ],
        ),
    ]
};

/// A key with its modifiers, as written in `keys.json` and compared with key presses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Chord {
    mods: u8,
    key: Key,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Char(char),
    F(u8),
    Named(&'static str),
}

const CTRL: u8 = 1;
const ALT: u8 = 2;
const SHIFT: u8 = 4;

/// Keys with names, as written in `keys.json`.
const NAMED: &[(&str, KeyCode)] = &[
    ("enter", KeyCode::Enter),
    ("esc", KeyCode::Esc),
    ("tab", KeyCode::Tab),
    ("backspace", KeyCode::Backspace),
    ("delete", KeyCode::Delete),
    ("insert", KeyCode::Insert),
    ("home", KeyCode::Home),
    ("end", KeyCode::End),
    ("pageup", KeyCode::PageUp),
    ("pagedown", KeyCode::PageDown),
    ("up", KeyCode::Up),
    ("down", KeyCode::Down),
    ("left", KeyCode::Left),
    ("right", KeyCode::Right),
];

impl Chord {
    /// Reads `ctrl-shift-z`, `alt-enter`, `ctrl--`, `f2`, …
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim().to_lowercase();
        let (mods_part, key_part) = match text.strip_suffix("--") {
            Some(rest) => (rest, "-"),
            None => text.rsplit_once('-').unwrap_or(("", &text)),
        };
        let mut mods = 0;
        for m in mods_part.split('-').filter(|m| !m.is_empty()) {
            mods |= match m {
                "ctrl" | "control" => CTRL,
                "alt" | "meta" | "option" => ALT,
                "shift" => SHIFT,
                _ => return None,
            };
        }
        let key = match key_part {
            "escape" => Key::Named("esc"),
            "space" => Key::Char(' '),
            "return" => Key::Named("enter"),
            k if NAMED.iter().any(|(n, _)| *n == k) => {
                Key::Named(NAMED.iter().find(|(n, _)| *n == k).unwrap().0)
            }
            k if k.len() > 1 && k.starts_with('f') => Key::F(k[1..].parse().ok()?),
            k => {
                let mut chars = k.chars();
                let c = chars.next()?;
                if chars.next().is_some() {
                    return None;
                }
                Key::Char(c)
            }
        };
        Some(Self { mods, key })
    }

    /// A key press in the same form. Shifted letters count as shift plus the letter; other
    /// shifted characters (`?`, `_`) are the character alone, as the keyboard layout made them.
    pub fn from_event(event: KeyEvent) -> Option<Self> {
        let m = event.modifiers;
        let mut mods = 0;
        if m.contains(KeyModifiers::CONTROL) {
            mods |= CTRL;
        }
        if m.contains(KeyModifiers::ALT) {
            mods |= ALT;
        }
        if m.contains(KeyModifiers::SHIFT) {
            mods |= SHIFT;
        }
        let key = match event.code {
            KeyCode::Char(c) if c.is_alphabetic() => {
                if c.is_uppercase() {
                    mods |= SHIFT;
                }
                Key::Char(c.to_lowercase().next().unwrap_or(c))
            }
            KeyCode::Char(c) => {
                if c != ' ' {
                    mods &= !SHIFT;
                }
                Key::Char(c)
            }
            KeyCode::BackTab => {
                mods |= SHIFT;
                Key::Named("tab")
            }
            KeyCode::F(n) => Key::F(n),
            code => Key::Named(NAMED.iter().find(|(_, c)| *c == code)?.0),
        };
        Some(Self { mods, key })
    }
}

impl fmt::Display for Chord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (bit, name) in [(CTRL, "ctrl-"), (ALT, "alt-"), (SHIFT, "shift-")] {
            if self.mods & bit != 0 {
                f.write_str(name)?;
            }
        }
        match self.key {
            Key::Char(' ') => f.write_str("space"),
            Key::Char(c) => write!(f, "{c}"),
            Key::F(n) => write!(f, "f{n}"),
            Key::Named(n) => f.write_str(n),
        }
    }
}

pub struct Keymap {
    bindings: BTreeMap<(Context, Chord), Action>,
}

impl Default for Keymap {
    fn default() -> Self {
        let mut bindings = BTreeMap::new();
        for (context, keys) in DEFAULTS {
            for (key, action) in *keys {
                let chord = Chord::parse(key).expect("default key bindings parse");
                bindings.insert((*context, chord), *action);
            }
        }
        Self { bindings }
    }
}

impl Keymap {
    /// The defaults with the changes from `keys.json`, if there is one, and what in it could
    /// not be used (shown to the person; the rest still applies).
    pub fn load(path: &Path) -> (Self, Vec<String>) {
        let mut map = Self::default();
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (map, Vec::new()),
            Err(e) => return (map, vec![format!("{}: {e}", path.display())]),
        };
        let problems = map.apply(&text);
        let problems = problems
            .into_iter()
            .map(|p| format!("{}: {p}", path.display()))
            .collect();
        (map, problems)
    }

    /// Applies a `keys.json` text over the current bindings; returns what could not be used.
    pub fn apply(&mut self, text: &str) -> Vec<String> {
        type File = BTreeMap<Context, BTreeMap<String, Option<String>>>;
        let file: File = match serde_json::from_str(text) {
            Ok(file) => file,
            Err(e) => return vec![format!("not read ({e}); using the default keys")],
        };
        let mut problems = Vec::new();
        for (context, keys) in file {
            for (key, action) in keys {
                let Some(chord) = Chord::parse(&key) else {
                    problems.push(format!("unknown key \"{key}\""));
                    continue;
                };
                match action.as_deref().map(|a| (a, Action::from_name(a))) {
                    None => {
                        self.bindings.remove(&(context, chord));
                    }
                    Some((_, Some(action))) => {
                        self.bindings.insert((context, chord), action);
                    }
                    Some((name, None)) => problems.push(format!("unknown action \"{name}\"")),
                }
            }
        }
        problems
    }

    pub fn action(&self, context: Context, key: KeyEvent) -> Option<Action> {
        let chord = Chord::from_event(key)?;
        self.bindings.get(&(context, chord)).copied()
    }

    /// Every binding, by context, for `blockterm keys`.
    pub fn describe(&self) -> String {
        let mut out = String::new();
        for context in Context::ALL {
            out.push_str(&format!("{}:\n", context.name()));
            for ((_, chord), action) in self.bindings.range((context, MIN)..=(context, MAX)) {
                out.push_str(&format!(
                    "  {:<20} {:<20} {}\n",
                    chord.to_string(),
                    action.name(),
                    action.about()
                ));
            }
        }
        out
    }
}

const MIN: Chord = Chord {
    mods: 0,
    key: Key::Char('\0'),
};
const MAX: Chord = Chord {
    mods: u8::MAX,
    key: Key::Named("~~~~"),
};

#[cfg(test)]
mod tests {
    use super::*;

    fn press(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, mods)
    }

    #[test]
    fn reads_keys_like_herdr_and_matches_presses() {
        let ctrl_shift = KeyModifiers::CONTROL | KeyModifiers::SHIFT;
        let chord = Chord::parse("ctrl-shift-z").unwrap();
        assert_eq!(
            Chord::from_event(press(KeyCode::Char('Z'), ctrl_shift)),
            Some(chord)
        );
        assert_eq!(
            Chord::from_event(press(KeyCode::Char('z'), ctrl_shift)),
            Some(chord)
        );
        assert_eq!(chord.to_string(), "ctrl-shift-z");
        assert_eq!(Chord::parse("ctrl--").unwrap().to_string(), "ctrl--");
        assert_eq!(
            Chord::from_event(press(KeyCode::Char('_'), ctrl_shift)),
            Chord::parse("ctrl-_")
        );
        assert_eq!(
            Chord::from_event(press(KeyCode::BackTab, KeyModifiers::SHIFT)),
            Chord::parse("shift-tab")
        );
        assert_eq!(Chord::parse("Escape"), Chord::parse("esc"));
        assert_eq!(Chord::parse("hyper-x"), None);
    }

    #[test]
    fn a_keys_file_rebinds_unbinds_and_reports_mistakes() {
        let mut map = Keymap::default();
        let redo = press(KeyCode::Char('y'), KeyModifiers::CONTROL);
        let old_redo = press(
            KeyCode::Char('Z'),
            KeyModifiers::CONTROL | KeyModifiers::SHIFT,
        );
        assert_eq!(map.action(Context::Input, old_redo), Some(Action::Redo));
        let problems = map.apply(
            r#"{ "input": { "ctrl-y": "redo", "ctrl-shift-z": null, "ctrl-q": "fly" },
                 "block": { "hyper-k": "rerun" } }"#,
        );
        assert_eq!(map.action(Context::Input, redo), Some(Action::Redo));
        assert_eq!(map.action(Context::Input, old_redo), None);
        assert_eq!(
            problems,
            ["unknown action \"fly\"", "unknown key \"hyper-k\""]
        );
        assert_eq!(map.apply("{ nope").len(), 1);
    }

    #[test]
    fn lists_every_binding() {
        let text = Keymap::default().describe();
        assert!(text.contains("ctrl-shift-z"));
        assert!(text.contains("copy-output"));
    }
}
