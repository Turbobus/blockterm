//! Tab completion of file and folder names for the word before the cursor.

use std::path::{Path, PathBuf};

#[derive(Debug, PartialEq, Eq)]
pub struct Completion {
    /// Text to insert at the cursor.
    pub insert: String,
    /// Shown when several names match.
    pub candidates: Vec<String>,
}

/// Completes the last word of `before_cursor`, relative to `cwd`.
/// `escape` writes a name as the shell needs it typed (see `ShellKind::escape_word`).
pub fn complete_path(
    before_cursor: &str,
    cwd: &str,
    escape: impl Fn(&str) -> String,
) -> Option<Completion> {
    let word_start = before_cursor
        .rfind(|c: char| c.is_whitespace() || c == '=')
        .map_or(0, |i| i + 1);
    let word = &before_cursor[word_start..];
    let separator = |c: char| c == '/' || (cfg!(windows) && c == '\\');
    let (dir_part, prefix) = match word.rfind(separator) {
        Some(i) => (&word[..=i], &word[i + 1..]),
        None => ("", word),
    };
    let dir = resolve_dir(dir_part, cwd)?;
    let show_hidden = prefix.starts_with('.');
    let mut matches: Vec<(String, bool)> = std::fs::read_dir(&dir)
        .ok()?
        .filter_map(Result::ok)
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let ok = name.starts_with(prefix) && (show_hidden || !name.starts_with('.'));
            ok.then(|| (name, e.path().is_dir()))
        })
        .collect();
    matches.sort();
    match matches.len() {
        0 => None,
        1 => {
            let (name, is_dir) = &matches[0];
            let suffix = if *is_dir { "/" } else { " " };
            Some(Completion {
                insert: format!("{}{suffix}", escape(&name[prefix.len()..])),
                candidates: Vec::new(),
            })
        }
        _ => {
            let common = common_prefix(matches.iter().map(|(n, _)| n.as_str()));
            Some(Completion {
                insert: escape(&common[prefix.len()..]),
                candidates: matches
                    .into_iter()
                    .map(|(n, d)| if d { format!("{n}/") } else { n })
                    .collect(),
            })
        }
    }
}

fn resolve_dir(dir_part: &str, cwd: &str) -> Option<PathBuf> {
    let expanded = if let Some(rest) = dir_part.strip_prefix("~/") {
        dirs::home_dir()?.join(rest)
    } else if dir_part == "~" {
        dirs::home_dir()?
    } else {
        PathBuf::from(dir_part)
    };
    let dir = if expanded.as_os_str().is_empty() {
        PathBuf::from(cwd)
    } else if expanded.is_absolute() {
        expanded
    } else {
        Path::new(cwd).join(expanded)
    };
    dir.is_dir().then_some(dir)
}

fn common_prefix<'a>(mut names: impl Iterator<Item = &'a str>) -> String {
    let Some(first) = names.next() else {
        return String::new();
    };
    let mut end = first.len();
    for name in names {
        end = first
            .char_indices()
            .zip(name.chars())
            .take_while(|((_, a), b)| a == b)
            .last()
            .map_or(0, |((i, c), _)| i + c.len_utf8())
            .min(end);
    }
    first[..end].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completes_unique_and_common_prefixes() {
        let zsh = |w: &str| crate::shell::ShellKind::Zsh.escape_word(w);
        let dir = std::env::temp_dir().join(format!("blockterm-complete-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("projects")).unwrap();
        std::fs::write(dir.join("notes one.txt"), "").unwrap();
        std::fs::write(dir.join("notes two.txt"), "").unwrap();
        let cwd = dir.to_str().unwrap();
        assert_eq!(complete_path("cd pro", cwd, zsh).unwrap().insert, "jects/");
        let c = complete_path("cat no", cwd, zsh).unwrap();
        assert_eq!(c.insert, "tes\\ ");
        assert_eq!(c.candidates.len(), 2);
        assert_eq!(complete_path("ls zz", cwd, zsh), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
