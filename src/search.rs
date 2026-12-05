//! History search over blockterm's own store, with Atuin's fuzzy query syntax:
//!
//! - `word`   the word's letters in order, gaps allowed (fuzzy)
//! - `'word`  exactly that text somewhere
//! - `^word`  the command starts with it
//! - `word$`  the command ends with it
//! - `!word`  the command does not contain it
//!
//! Terms separated by spaces must all match. Lowercase terms ignore case; a capital letter makes
//! that term case-sensitive. Better matches come first (the letters together, at the start of a
//! word), and the newest command first among equally good ones.

use crate::git;
use crate::store::{HistoryEntry, HistoryFilter, Store};

/// Which commands the history list shows; Tab cycles through them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Global,
    Session,
    Directory,
    Workspace,
}

impl Mode {
    pub fn next(self) -> Self {
        match self {
            Mode::Global => Mode::Session,
            Mode::Session => Mode::Directory,
            Mode::Directory => Mode::Workspace,
            Mode::Workspace => Mode::Global,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Mode::Global => "global",
            Mode::Session => "session",
            Mode::Directory => "directory",
            Mode::Workspace => "workspace",
        }
    }

    fn filter(self, session: &str, cwd: &str) -> HistoryFilter {
        match self {
            Mode::Global => HistoryFilter::All,
            Mode::Session => HistoryFilter::Session(session.to_string()),
            Mode::Directory => HistoryFilter::Directory(cwd.to_string()),
            Mode::Workspace => git::repo_root(cwd).map_or_else(
                || HistoryFilter::Directory(cwd.to_string()),
                HistoryFilter::Below,
            ),
        }
    }
}

/// A history entry that matched, with the byte positions to highlight.
#[derive(Clone, Debug, PartialEq)]
pub struct Match {
    pub entry: HistoryEntry,
    pub positions: Vec<usize>,
}

/// Candidates read from the store before matching; plenty for a personal history.
const CANDIDATES: usize = 50_000;

pub fn search(
    store: &Store,
    query: &str,
    mode: Mode,
    session: &str,
    cwd: &str,
    limit: usize,
) -> Vec<Match> {
    let terms = parse(query);
    let entries = store
        .history(&mode.filter(session, cwd), CANDIDATES)
        .unwrap_or_default();
    // Entries arrive newest first; the stable sort keeps that order within each quality tier.
    let mut found: Vec<(Quality, Match)> = entries
        .into_iter()
        .filter_map(|entry| {
            let (positions, quality) = matches(&terms, &entry.command)?;
            Some((quality, Match { entry, positions }))
        })
        .collect();
    found.sort_by_key(|a| std::cmp::Reverse(a.0));
    found.into_iter().take(limit).map(|(_, m)| m).collect()
}

/// How well a command matched; the worst term decides.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Quality {
    /// Letters scattered far apart.
    Loose,
    /// Letters in order with small gaps.
    Close,
    /// The letters together.
    Together,
    /// The letters together, starting a word.
    WordStart,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Kind {
    Fuzzy,
    Exact,
    Prefix,
    Suffix,
    Not,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Term {
    kind: Kind,
    text: String,
    case_sensitive: bool,
}

fn parse(query: &str) -> Vec<Term> {
    query
        .split_whitespace()
        .filter_map(|raw| {
            let (kind, text) = if let Some(rest) = raw.strip_prefix('!') {
                (Kind::Not, rest)
            } else if let Some(rest) = raw.strip_prefix('\'') {
                (Kind::Exact, rest)
            } else if let Some(rest) = raw.strip_prefix('^') {
                (Kind::Prefix, rest)
            } else if let Some(rest) = raw.strip_suffix('$') {
                (Kind::Suffix, rest)
            } else {
                (Kind::Fuzzy, raw)
            };
            (!text.is_empty()).then(|| Term {
                kind,
                case_sensitive: text.chars().any(char::is_uppercase),
                text: text.to_string(),
            })
        })
        .collect()
}

/// The positions matched by all terms and how well, or `None` when one term fails.
fn matches(terms: &[Term], command: &str) -> Option<(Vec<usize>, Quality)> {
    let lower = command.to_lowercase();
    let mut positions = Vec::new();
    let mut quality = Quality::WordStart;
    for term in terms {
        // Lowercasing can change byte lengths (rare); fall back to exact case then.
        let hay = if term.case_sensitive || lower.len() != command.len() {
            command
        } else {
            lower.as_str()
        };
        let needle = if term.case_sensitive {
            term.text.clone()
        } else {
            term.text.to_lowercase()
        };
        match term.kind {
            Kind::Not => {
                if hay.contains(&needle) {
                    return None;
                }
            }
            Kind::Exact => {
                let at = hay.find(&needle)?;
                positions.extend(at..at + needle.len());
                quality = quality.min(if word_start(hay, at) {
                    Quality::WordStart
                } else {
                    Quality::Together
                });
            }
            Kind::Prefix => {
                if !hay.starts_with(&needle) {
                    return None;
                }
                positions.extend(0..needle.len());
            }
            Kind::Suffix => {
                if !hay.ends_with(&needle) {
                    return None;
                }
                positions.extend(hay.len() - needle.len()..hay.len());
            }
            Kind::Fuzzy => {
                let found = fuzzy(hay, &needle)?;
                quality = quality.min(fuzzy_quality(hay, &found, needle.len()));
                positions.extend(found);
            }
        }
    }
    positions.sort_unstable();
    positions.dedup();
    Some((positions, quality))
}

fn word_start(hay: &str, at: usize) -> bool {
    at == 0 || hay[..at].ends_with(|c: char| c.is_whitespace() || "/-_.:=@'\"(".contains(c))
}

fn fuzzy_quality(hay: &str, positions: &[usize], needle_len: usize) -> Quality {
    let (first, last) = (positions[0], positions[positions.len() - 1]);
    let span = last + 1 - first;
    if span == needle_len {
        if word_start(hay, first) {
            Quality::WordStart
        } else {
            Quality::Together
        }
    } else if span <= needle_len * 3 {
        Quality::Close
    } else {
        Quality::Loose
    }
}

/// The needle's characters in order; prefers a contiguous run when there is one.
fn fuzzy(hay: &str, needle: &str) -> Option<Vec<usize>> {
    if let Some(at) = hay.find(needle) {
        return Some((at..at + needle.len()).collect());
    }
    let mut positions = Vec::new();
    let mut chars = hay.char_indices();
    for n in needle.chars() {
        let (i, c) = chars.by_ref().find(|(_, c)| *c == n)?;
        positions.extend(i..i + c.len_utf8());
    }
    Some(positions)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(query: &str, command: &str) -> bool {
        matches(&parse(query), command).is_some()
    }

    #[test]
    fn atuin_query_syntax() {
        assert!(hit("gco", "git checkout main"));
        assert!(hit("git main", "git checkout main"));
        assert!(!hit("git !main", "git checkout main"));
        assert!(hit("^git", "git status"));
        assert!(!hit("^status", "git status"));
        assert!(hit("status$", "git status"));
        assert!(hit("'check", "git checkout"));
        assert!(!hit("'gck", "git checkout"));
        assert!(
            !hit("Git", "git status"),
            "a capital letter makes the term case-sensitive"
        );
        assert!(hit("GIT", "GIT_DIR=x git"));
    }

    #[test]
    fn contiguous_matches_are_highlighted_as_a_run() {
        let positions = |q: &str, c: &str| matches(&parse(q), c).map(|(p, _)| p);
        assert_eq!(positions("stat", "git status"), Some(vec![4, 5, 6, 7]));
        assert_eq!(positions("gs", "git status"), Some(vec![0, 4]));
    }

    #[test]
    fn better_matches_rank_higher() {
        let quality = |q: &str, c: &str| matches(&parse(q), c).map(|(_, q)| q).unwrap();
        assert_eq!(quality("stat", "git status"), Quality::WordStart);
        assert_eq!(quality("tatu", "git status"), Quality::Together);
        assert_eq!(quality("gst", "git st"), Quality::Close);
        assert_eq!(
            quality("gst", "grep -r foo src && make test"),
            Quality::Loose
        );
    }
}
