//! Tells Herdr Core how to bring this window back after a reboot or crash: a signed OSC 7577
//! report ("run `blockterm --resume <session>` in <folder>"), as herdr-core's
//! `resume/protocol.rs` reads it. Only inside Herdr (when `OSC7577_TOKEN` is set).

use std::io::Write;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine;

pub fn report_resume(session_id: &str, cwd: &str) {
    let Ok(token) = std::env::var("OSC7577_TOKEN") else {
        return;
    };
    if token.is_empty() {
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let Some(exe) = exe.to_str() else { return };
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let body = build_body(
        std::process::id(),
        time,
        &[exe, "--resume", session_id],
        cwd,
    );
    let frame = format!(
        "\x1b]7577;{body}:mac={}\x1b\\",
        crate::resume::mac(&body, &token)
    );
    let mut out = std::io::stdout();
    let _ = out.write_all(frame.as_bytes());
    let _ = out.flush();
}

fn build_body(pid: u32, time: u64, argv: &[&str], cwd: &str) -> String {
    let b64 = |s: &str| base64::engine::general_purpose::STANDARD.encode(s);
    let argv: Vec<String> = argv.iter().map(|a| b64(a)).collect();
    format!(
        "pid={pid}:time={time}:argv={}:cwd={}",
        argv.join(","),
        b64(cwd)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_herdr_cores_published_test_report() {
        let body = build_body(74877, 1795543200, &["lazygit"], "/home/user/src/project");
        assert_eq!(
            body,
            "pid=74877:time=1795543200:argv=bGF6eWdpdA==:cwd=L2hvbWUvdXNlci9zcmMvcHJvamVjdA=="
        );
        assert_eq!(
            crate::resume::mac(&body, "dummy-token-replace-me"),
            "35cb909805c380336efd3689a125acc774a9dec8422a1d21492ebec06ca758e1"
        );
    }
}
