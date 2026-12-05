//! Resume reports (OSC 7577, as herdr-core defines them): a program says how to start it again
//! if its terminal is lost (Claude Code via the herdr-resume plugin sends
//! `claude --resume <session>`). blockterm gives its own shell a token, so programs it runs
//! report to it; after a restart it runs the command of the program that was still running.
//! blockterm sends its own report to an outer Herdr the same way (see `herdr.rs`).

use base64::Engine;
use sha2::{Digest, Sha256};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Report {
    /// Start this again (argv, and the folder to start it in).
    Set {
        argv: Vec<String>,
        cwd: Option<String>,
    },
    /// The program no longer wants to be started again.
    Clear,
}

/// A fresh random token for the shell's environment (`OSC7577_TOKEN`).
pub fn new_token() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// `sha256("<body before :mac>:<token>")` in hex, as herdr-core computes it.
pub fn mac(body: &str, token: &str) -> String {
    let digest = Sha256::digest(format!("{body}:{token}").as_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// Checks a report's signature against our token and reads it. Unsigned or forged reports,
/// and malformed ones, give `None`.
pub fn verify(body: &[u8], token: &str) -> Option<Report> {
    let text = std::str::from_utf8(body).ok()?;
    let (signed, sent) = text.rsplit_once(":mac=")?;
    if mac(signed, token) != sent {
        return None;
    }
    let mut argv = None;
    let mut cwd = None;
    let mut clear = false;
    for field in signed.split(':') {
        let (key, value) = field.split_once('=')?;
        match key {
            "argv" => argv = Some(value.split(',').map(decode).collect::<Option<Vec<_>>>()?),
            "cwd" => cwd = Some(decode(value)?),
            "clear" => clear = value == "1",
            _ => {}
        }
    }
    match (clear, argv) {
        (true, _) => Some(Report::Clear),
        (false, Some(argv)) if !argv.is_empty() => Some(Report::Set { argv, cwd }),
        _ => None,
    }
}

fn decode(value: &str) -> Option<String> {
    let engine = base64::engine::general_purpose::STANDARD;
    let bytes = engine
        .decode(value)
        .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(value))
        .ok()?;
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signed(body: &str, token: &str) -> String {
        format!("{body}:mac={}", mac(body, token))
    }

    #[test]
    fn matches_herdr_cores_published_mac() {
        let body =
            "pid=74877:time=1795543200:argv=bGF6eWdpdA==:cwd=L2hvbWUvdXNlci9zcmMvcHJvamVjdA==";
        assert_eq!(
            mac(body, "dummy-token-replace-me"),
            "35cb909805c380336efd3689a125acc774a9dec8422a1d21492ebec06ca758e1"
        );
    }

    #[test]
    fn reads_signed_reports_and_rejects_others() {
        let b64 = |s: &str| base64::engine::general_purpose::STANDARD.encode(s);
        let body = format!(
            "pid=5:time=1:argv={},{},{}:cwd={}",
            b64("claude"),
            b64("--resume"),
            b64("abc-123"),
            b64("/home/j o")
        );
        let report = verify(signed(&body, "t").as_bytes(), "t");
        assert_eq!(
            report,
            Some(Report::Set {
                argv: vec!["claude".into(), "--resume".into(), "abc-123".into()],
                cwd: Some("/home/j o".into())
            })
        );
        assert_eq!(verify(signed(&body, "other").as_bytes(), "t"), None);
        assert_eq!(
            verify(signed("pid=5:time=1:clear=1", "t").as_bytes(), "t"),
            Some(Report::Clear)
        );
    }
}
