//! Colours for the command being typed, after zsh-syntax-highlighting's defaults: known commands
//! green, unknown ones bold red, keywords and strings yellow, variables in strings cyan, existing
//! paths underlined, globs blue, comments grey.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Command,
    UnknownCommand,
    Reserved,
    Precommand,
    String,
    Variable,
    Comment,
    Path,
    Glob,
    Redirect,
    Substitution,
}

/// A coloured byte range of the input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Token {
    pub start: usize,
    pub end: usize,
    pub kind: Kind,
}

/// Words after which a command name is still expected.
const KEEPS_COMMAND: &[&str] = &[
    "if", "then", "elif", "else", "while", "until", "do", "time", "!", "{", "repeat",
];
/// Precommand options followed by a value (`sudo -u root …`).
const OPTIONS_WITH_VALUE: &[&str] = &["-u", "-g", "-C", "-p", "-U", "-h", "-D", "-r", "-t"];
const PRECOMMANDS: &[&str] = &[
    "sudo",
    "doas",
    "nohup",
    "exec",
    "command",
    "builtin",
    "noglob",
    "nice",
    "env",
    "time",
    "nocorrect",
];

/// What the shell knows, plus a cache of path lookups.
#[derive(Default)]
pub struct Highlighter {
    names: HashSet<String>,
    keywords: &'static [&'static str],
    paths: HashMap<PathBuf, bool>,
}

impl Highlighter {
    /// For a shell with these keywords (`ShellKind::keywords`).
    pub fn for_keywords(keywords: &'static [&'static str]) -> Self {
        Self {
            keywords,
            ..Self::default()
        }
    }

    pub fn set_names(&mut self, names: HashSet<String>) {
        self.names = names;
    }

    /// Paths may have appeared or gone (a command ran, the folder changed).
    pub fn forget_paths(&mut self) {
        self.paths.clear();
    }

    pub fn tokens(&mut self, text: &str, cwd: &str) -> Vec<Token> {
        let mut tokens = Vec::new();
        let bytes = text.as_bytes();
        let mut i = 0;
        let mut expect_command = true;
        let mut after_redirect = false;
        let mut after_precommand = false;
        let mut option_value_next = false;
        while i < bytes.len() {
            let c = bytes[i];
            if c == b' ' || c == b'\t' {
                i += 1;
                continue;
            }
            if c == b'#' {
                let end = text[i..].find('\n').map_or(text.len(), |n| i + n);
                tokens.push(Token {
                    start: i,
                    end,
                    kind: Kind::Comment,
                });
                i = end;
                continue;
            }
            if let Some(len) = separator_len(&bytes[i..]) {
                expect_command = true;
                after_redirect = false;
                after_precommand = false;
                i += len;
                continue;
            }
            if let Some(len) = redirect_len(&bytes[i..]) {
                tokens.push(Token {
                    start: i,
                    end: i + len,
                    kind: Kind::Redirect,
                });
                after_redirect = true;
                i += len;
                continue;
            }
            let (end, parts) = scan_word(text, i);
            let word = &text[i..end];
            if expect_command && !after_redirect {
                let kind = if is_assignment(word) {
                    None
                } else if option_value_next {
                    option_value_next = false;
                    None // the value of a precommand option
                } else if self.keywords.contains(&word) {
                    expect_command = KEEPS_COMMAND.contains(&word);
                    Some(Kind::Reserved)
                } else if PRECOMMANDS.contains(&word) {
                    after_precommand = true;
                    Some(Kind::Precommand)
                } else if after_precommand && word.starts_with('-') {
                    option_value_next = OPTIONS_WITH_VALUE.contains(&word);
                    None // an option of the precommand
                } else {
                    expect_command = false;
                    after_precommand = false;
                    Some(if self.is_command(word, cwd) {
                        Kind::Command
                    } else {
                        Kind::UnknownCommand
                    })
                };
                if let Some(kind) = kind {
                    tokens.push(Token {
                        start: i,
                        end,
                        kind,
                    });
                }
                tokens.extend(parts.into_iter().filter(|t| t.kind == Kind::Substitution));
            } else {
                if parts.is_empty() && self.path_exists(word, cwd) {
                    tokens.push(Token {
                        start: i,
                        end,
                        kind: Kind::Path,
                    });
                }
                tokens.extend(parts);
                after_redirect = false;
            }
            i = end;
        }
        tokens.sort_by_key(|t| t.start);
        tokens
    }

    fn is_command(&mut self, word: &str, cwd: &str) -> bool {
        let unquoted = word.trim_matches(|c| c == '\'' || c == '"');
        if self.names.contains(unquoted) {
            return true;
        }
        if unquoted.contains('/') {
            let path = resolve(unquoted, cwd);
            return path.is_file() || path.is_dir();
        }
        // Not known at startup: maybe installed since; look it up on PATH once.
        let found = std::env::var_os("PATH")
            .is_some_and(|p| std::env::split_paths(&p).any(|dir| dir.join(unquoted).is_file()));
        if found {
            self.names.insert(unquoted.to_string());
        }
        found
    }

    fn path_exists(&mut self, word: &str, cwd: &str) -> bool {
        if word.starts_with('-') || word.is_empty() || word.contains('$') {
            return false;
        }
        let path = resolve(&word.replace("\\ ", " "), cwd);
        *self
            .paths
            .entry(path.clone())
            .or_insert_with(|| path.exists())
    }
}

fn resolve(word: &str, cwd: &str) -> PathBuf {
    if let Some(rest) = word.strip_prefix("~/") {
        dirs::home_dir().map(|h| h.join(rest)).unwrap_or_default()
    } else if word == "~" {
        dirs::home_dir().unwrap_or_default()
    } else if Path::new(word).is_absolute() {
        PathBuf::from(word)
    } else {
        Path::new(cwd).join(word)
    }
}

fn separator_len(b: &[u8]) -> Option<usize> {
    match b {
        [b'&', b'&', ..] | [b'|', b'|', ..] | [b';', b';', ..] | [b'|', b'&', ..] => Some(2),
        [b'|' | b';' | b'&' | b'\n' | b'(' | b')', ..] => Some(1),
        _ => None,
    }
}

fn redirect_len(b: &[u8]) -> Option<usize> {
    let digits = b.iter().take_while(|c| c.is_ascii_digit()).count();
    let rest = &b[digits..];
    let op = match rest {
        [b'&', b'>', b'>', ..] => 3,
        [b'>', b'>', ..]
        | [b'<', b'<', ..]
        | [b'&', b'>', ..]
        | [b'>', b'&', ..]
        | [b'<', b'&', ..]
        | [b'>', b'|', ..] => 2,
        [b'>' | b'<', ..] => 1,
        _ => return None,
    };
    Some(digits + op)
}

fn is_assignment(word: &str) -> bool {
    match word.find('=') {
        Some(0) | None => false,
        Some(i) => word[..i]
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_'),
    }
}

/// Finds where a word ends and the coloured parts inside it (strings, variables, globs, `$(`).
fn scan_word(text: &str, start: usize) -> (usize, Vec<Token>) {
    let b = text.as_bytes();
    let mut parts = Vec::new();
    let mut i = start;
    while i < b.len() {
        match b[i] {
            b' ' | b'\t' | b'\n' | b'|' | b';' | b'&' | b'<' | b'>' | b'(' | b')' => break,
            b'\\' => i = (i + 2).min(b.len()),
            b'\'' => {
                let end = text[i + 1..].find('\'').map_or(b.len(), |n| i + 1 + n + 1);
                parts.push(Token {
                    start: i,
                    end,
                    kind: Kind::String,
                });
                i = end;
            }
            b'"' => {
                let s = i;
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    if b[i] == b'\\' {
                        i += 1;
                    } else if b[i] == b'$' {
                        let v = i;
                        i += 1;
                        if i < b.len() && b[i] == b'{' {
                            i = text[i..].find('}').map_or(b.len(), |n| i + n + 1);
                        } else {
                            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                                i += 1;
                            }
                        }
                        parts.push(Token {
                            start: v,
                            end: i,
                            kind: Kind::Variable,
                        });
                        continue;
                    }
                    i += 1;
                }
                i = (i + 1).min(b.len());
                parts.push(Token {
                    start: s,
                    end: i,
                    kind: Kind::String,
                });
            }
            b'$' if b.get(i + 1) == Some(&b'(') => {
                parts.push(Token {
                    start: i,
                    end: i + 2,
                    kind: Kind::Substitution,
                });
                let close = matching_paren(b, i + 1);
                if close < b.len() {
                    parts.push(Token {
                        start: close,
                        end: close + 1,
                        kind: Kind::Substitution,
                    });
                }
                i = (close + 1).min(b.len());
            }
            b'`' => {
                parts.push(Token {
                    start: i,
                    end: i + 1,
                    kind: Kind::Substitution,
                });
                let close = text[i + 1..].find('`').map_or(b.len(), |n| i + 1 + n);
                if close < b.len() {
                    parts.push(Token {
                        start: close,
                        end: close + 1,
                        kind: Kind::Substitution,
                    });
                }
                i = (close + 1).min(b.len());
            }
            b'*' | b'?' | b'[' => {
                parts.push(Token {
                    start: i,
                    end: i + 1,
                    kind: Kind::Glob,
                });
                i += 1;
            }
            _ => i += text[i..].chars().next().map_or(1, char::len_utf8),
        }
    }
    // Strings' own variables sit inside them; keep both, the variable drawn on top.
    parts.sort_by_key(|t| (t.start, t.kind == Kind::Variable));
    (i, parts)
}

fn matching_paren(b: &[u8], open: usize) -> usize {
    let mut depth = 0;
    for (i, &c) in b.iter().enumerate().skip(open) {
        match c {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return i;
                }
            }
            _ => {}
        }
    }
    b.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(text: &str) -> Vec<(String, Kind)> {
        let mut h = Highlighter::for_keywords(crate::shell::ShellKind::Zsh.keywords());
        h.set_names(
            ["ls", "git", "echo", "grep"]
                .iter()
                .map(|s| s.to_string())
                .collect(),
        );
        // The repository is the folder: `src` exists there on every system.
        h.tokens(text, env!("CARGO_MANIFEST_DIR"))
            .into_iter()
            .map(|t| (text[t.start..t.end].to_string(), t.kind))
            .collect()
    }

    #[test]
    fn commands_after_separators_and_precommands() {
        let k = kinds("sudo -u root ls src | grep x && nope");
        assert!(k.contains(&("sudo".into(), Kind::Precommand)));
        assert!(k.contains(&("ls".into(), Kind::Command)));
        assert!(k.contains(&("src".into(), Kind::Path)));
        assert!(k.contains(&("grep".into(), Kind::Command)));
        assert!(k.contains(&("nope".into(), Kind::UnknownCommand)));
        assert!(!k.iter().any(|(w, _)| w == "x"));
    }

    #[test]
    fn strings_variables_redirects_and_comments() {
        let k = kinds("FOO=1 echo \"hi $USER\" 'x' > out # note");
        assert!(!k.iter().any(|(w, _)| w == "FOO=1"));
        assert!(k.contains(&("echo".into(), Kind::Command)));
        assert!(k.contains(&("\"hi $USER\"".into(), Kind::String)));
        assert!(k.contains(&("$USER".into(), Kind::Variable)));
        assert!(k.contains(&("'x'".into(), Kind::String)));
        assert!(k.contains(&(">".into(), Kind::Redirect)));
        assert!(k.contains(&("# note".into(), Kind::Comment)));
    }

    #[test]
    fn keywords_keep_expecting_a_command() {
        let k = kinds("if git status; then echo *.rs $(ls); fi");
        assert!(k.contains(&("if".into(), Kind::Reserved)));
        assert!(k.contains(&("git".into(), Kind::Command)));
        assert!(k.contains(&("then".into(), Kind::Reserved)));
        assert!(k.contains(&("$(".into(), Kind::Substitution)));
        assert!(k.contains(&("*".into(), Kind::Glob)));
        assert!(k.contains(&("fi".into(), Kind::Reserved)));
    }
}
