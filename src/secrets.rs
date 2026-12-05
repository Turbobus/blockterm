//! Replaces recognisable secrets with `[redacted]` before anything is saved: known token formats
//! (AWS, GitHub, Slack, Stripe, …), values after `password=` / `--token` and the like, Bearer
//! tokens, passwords in URLs and private key blocks. `$(…)` and `$VAR` are left alone, so
//! `TOKEN=$(get-token)` is kept as written. Only the saved copy is redacted; the screen keeps
//! showing what ran until restart.

use std::borrow::Cow;
use std::sync::LazyLock;

use regex::Regex;

use crate::blocks::Block;
use crate::terminal::styled::{Span, StyledLine};

pub const MARK: &str = "[redacted]";

/// (pattern, replacement): `$1`/`$2` keep the parts around the secret.
static RULES: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    let rule = |pattern: &str, replacement: &'static str| {
        (
            Regex::new(pattern).expect("valid secret pattern"),
            replacement,
        )
    };
    vec![
        // Private keys, when a whole block is in one text (a pasted command).
        rule(
            r"(?s)-----BEGIN [A-Z ]*PRIVATE KEY-----.*?-----END [A-Z ]*PRIVATE KEY-----",
            "[redacted private key]",
        ),
        // Known token formats.
        rule(r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b", MARK),
        rule(r"\bgh[pousr]_[A-Za-z0-9]{36,}\b", MARK),
        rule(r"\bgithub_pat_[A-Za-z0-9_]{40,}\b", MARK),
        rule(r"\bglpat-[A-Za-z0-9_-]{20,}", MARK),
        rule(r"\bxox[abposr]-[A-Za-z0-9-]{10,}", MARK),
        rule(r"https://hooks\.slack\.com/services/[A-Za-z0-9/]+", MARK),
        rule(r"\b(?:sk|rk)_(?:live|test)_[A-Za-z0-9]{16,}", MARK),
        rule(r"\bAIza[0-9A-Za-z_-]{35}\b", MARK),
        rule(r"\bnpm_[A-Za-z0-9]{36}\b", MARK),
        rule(r"\bsk-ant-[A-Za-z0-9_-]{20,}", MARK),
        rule(r"\bsk-(?:proj-)?[A-Za-z0-9_-]{32,}", MARK),
        rule(
            r"\beyJ[A-Za-z0-9_-]{8,}\.eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}",
            MARK,
        ),
        // Azure storage keys and SAS signatures.
        rule(r"(?i)(AccountKey=)[A-Za-z0-9+/=]{20,}", "${1}[redacted]"),
        rule(r"(?i)(\bsig=)[A-Za-z0-9%+/=]{20,}", "${1}[redacted]"),
        // Authorization headers.
        rule(
            r"(?i)(\b(?:bearer|basic)\s+)[A-Za-z0-9\-._~+/]{12,}=*",
            "${1}[redacted]",
        ),
        // user:password@ in URLs.
        rule(
            r"([a-zA-Z][a-zA-Z0-9+.-]*://[^\s/:@]+:)[^\s/@]+(@)",
            "${1}[redacted]${2}",
        ),
        // --password value, --token=value (not $(…) or $VAR).
        rule(
            r"(?i)(--(?:password|passwd|pass|token|secret|api-key|apikey|access-key|client-secret|private-key)(?:=|\s+))([^\s$`(][^\s]{5,})",
            "${1}[redacted]",
        ),
        // password=value, "api_key": "value", AWS_SECRET_ACCESS_KEY=value (not $(…) or $VAR).
        rule(
            r#"(?i)(\b[a-z0-9_.-]*(?:password|passwd|pwd|secret|token|api[_-]?key|apikey|access[_-]?key|private[_-]?key|client[_-]?secret|auth[_-]?key)[a-z0-9_.-]*["']?\s*[=:]\s*["']?)([^\s"'$`(){}\[\]][^\s"'`]{5,})"#,
            "${1}[redacted]",
        ),
    ]
});

/// The text with secrets replaced; borrowed when nothing matched.
pub fn redact(text: &str) -> Cow<'_, str> {
    let mut out = Cow::Borrowed(text);
    for (pattern, replacement) in RULES.iter() {
        if let Cow::Owned(changed) = pattern.replace_all(&out, *replacement) {
            out = Cow::Owned(changed);
        }
    }
    out
}

/// Output lines with secrets replaced. Lines of a private key block are replaced whole.
pub fn redact_lines(lines: &[StyledLine]) -> Vec<StyledLine> {
    let mut out = Vec::with_capacity(lines.len());
    let mut in_key = false;
    for line in lines {
        let text = line.plain_text();
        if text.contains("-----BEGIN") && text.contains("PRIVATE KEY-----") {
            in_key = true;
        }
        if in_key {
            if text.contains("-----END") {
                in_key = false;
            }
            out.push(plain_line("[redacted private key line]"));
            continue;
        }
        out.push(redact_line(line, &text));
    }
    out
}

/// One line: span by span to keep colours; whole-line when a secret crosses colour changes.
fn redact_line(line: &StyledLine, text: &str) -> StyledLine {
    let whole = redact(text);
    if let Cow::Borrowed(_) = whole {
        return line.clone();
    }
    let spans: Vec<Span> = line
        .spans
        .iter()
        .map(|s| Span {
            text: redact(&s.text).into_owned(),
            style: s.style,
        })
        .collect();
    let by_span = StyledLine { spans };
    if by_span.plain_text() == whole {
        by_span
    } else {
        plain_line(&whole)
    }
}

fn plain_line(text: &str) -> StyledLine {
    StyledLine {
        spans: vec![Span {
            text: text.to_string(),
            style: Default::default(),
        }],
    }
}

/// The copy of a block that may be saved.
pub fn redact_block(block: &Block) -> Block {
    Block {
        command: redact(&block.command).into_owned(),
        output: redact_lines(&block.output),
        ..block.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_known_formats_and_values_but_keeps_substitutions() {
        let cases = [
            (
                "curl -H 'Authorization: Bearer abcdefghijklmnop1234'",
                "curl -H 'Authorization: Bearer [redacted]'",
            ),
            (
                "export GITHUB_TOKEN=ghp_0123456789abcdefghijABCDEFGHIJ012345",
                "export GITHUB_TOKEN=[redacted]",
            ),
            (
                "mysql --password=hunter22 -u root",
                "mysql --password=[redacted] -u root",
            ),
            (
                "psql postgres://app:s3cretpw@db:5432/x",
                "psql postgres://app:[redacted]@db:5432/x",
            ),
            (
                "AWS_SECRET_ACCESS_KEY=wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY aws s3 ls",
                "AWS_SECRET_ACCESS_KEY=[redacted] aws s3 ls",
            ),
            (
                "az storage ls --connection-string 'AccountKey=abcdefghijklmnopqrstuvwx=='",
                "az storage ls --connection-string 'AccountKey=[redacted]'",
            ),
            (
                "echo eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0In0.c2lnbmF0dXJlMTIz",
                "echo [redacted]",
            ),
        ];
        for (input, expected) in cases {
            assert_eq!(redact(input), expected, "{input}");
        }
        for untouched in [
            "TOKEN=$(wayke-run token) curl -H \"Authorization: Bearer $TOKEN\"",
            "git push --force-with-lease",
            "password: true",
            "ls ~/secrets",
        ] {
            assert_eq!(redact(untouched), untouched);
        }
    }

    #[test]
    fn private_key_lines_and_coloured_lines() {
        let line = |t: &str| plain_line(t);
        let out = redact_lines(&[
            line("-----BEGIN OPENSSH PRIVATE KEY-----"),
            line("b3BlbnNzaC1rZXktdjEAAAAABG5vbmU="),
            line("-----END OPENSSH PRIVATE KEY-----"),
            line("token=abcdef123456"),
        ]);
        assert!(
            out[..3]
                .iter()
                .all(|l| l.plain_text() == "[redacted private key line]")
        );
        assert_eq!(out[3].plain_text(), "token=[redacted]");
    }
}
