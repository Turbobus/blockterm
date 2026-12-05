//! Autosuggestions, like zsh-autosuggestions: the newest command from history that starts with
//! what is typed, shown greyed after the cursor.

use crate::secrets;

/// Recent distinct commands, newest first.
#[derive(Default)]
pub struct Suggester {
    commands: Vec<String>,
}

/// Commands kept for suggestions; older ones are not suggested.
const MAX_COMMANDS: usize = 10_000;

impl Suggester {
    /// From history, newest first. Redacted commands are left out: suggesting `[redacted]`
    /// would be useless.
    pub fn new(commands: impl IntoIterator<Item = String>) -> Self {
        let commands = commands
            .into_iter()
            .filter(|c| !c.contains(secrets::MARK))
            .take(MAX_COMMANDS)
            .collect();
        Self { commands }
    }

    /// A command just run becomes the newest suggestion (as typed: it is only kept in memory).
    pub fn record(&mut self, command: &str) {
        let command = command.trim_end();
        if command.is_empty() {
            return;
        }
        self.commands.retain(|c| c != command);
        self.commands.insert(0, command.to_string());
        self.commands.truncate(MAX_COMMANDS);
    }

    /// The rest of the newest command that starts with `typed`.
    pub fn suggest(&self, typed: &str) -> Option<&str> {
        if typed.trim().is_empty() {
            return None;
        }
        self.commands
            .iter()
            .find(|c| c.len() > typed.len() && c.starts_with(typed))
            .map(|c| &c[typed.len()..])
    }
}

/// The first word of a suggestion, with the spaces before it (accepting word by word).
pub fn first_word(suggestion: &str) -> &str {
    let start = suggestion.len() - suggestion.trim_start().len();
    let end = suggestion[start..]
        .find(char::is_whitespace)
        .map_or(suggestion.len(), |i| start + i);
    &suggestion[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggests_the_newest_match_and_skips_redacted() {
        let mut s = Suggester::new([
            "git status".to_string(),
            "export TOKEN=[redacted]".to_string(),
            "git commit -m x".to_string(),
        ]);
        assert_eq!(s.suggest("git "), Some("status"));
        assert_eq!(s.suggest("export"), None);
        assert_eq!(s.suggest("git status"), None);
        assert_eq!(s.suggest("  "), None);
        s.record("git commit -m x");
        assert_eq!(s.suggest("git"), Some(" commit -m x"));
    }

    #[test]
    fn takes_one_word_at_a_time() {
        assert_eq!(first_word(" commit -m x"), " commit");
        assert_eq!(first_word("status"), "status");
        assert_eq!(first_word(""), "");
    }
}
