//! What differs between operating systems. The only module allowed `unsafe` (system calls).
#![allow(unsafe_code)]

use std::path::{Path, PathBuf};

/// Whether a process is still running (for session locks left by a crashed blockterm).
#[cfg(unix)]
pub fn process_alive(pid: u32) -> bool {
    // Signal 0 checks existence without sending anything.
    // SAFETY: kill() with signal 0 only checks the pid; it has no other effect.
    unsafe { libc::kill(pid as libc::pid_t, 0) == 0 }
}

#[cfg(windows)]
pub fn process_alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    // SAFETY: the handle is checked before use and closed exactly once.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return false;
        }
        let mut code = 0u32;
        let ok = GetExitCodeProcess(handle, &mut code) != 0;
        CloseHandle(handle);
        ok && code == STILL_ACTIVE as u32
    }
}

#[cfg(not(any(unix, windows)))]
pub fn process_alive(_pid: u32) -> bool {
    true // no cheap check: a lock file counts as held; a clean exit removes it
}

/// Makes a file readable only by its owner. On Windows, files under the user's local app data
/// already are (the folder's permissions are inherited), so nothing is changed there.
pub fn restrict_to_owner(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// Hidden files: a leading dot everywhere, and the hidden attribute on Windows.
pub fn is_hidden(entry: &std::fs::DirEntry) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
        if entry
            .metadata()
            .is_ok_and(|m| m.file_attributes() & FILE_ATTRIBUTE_HIDDEN != 0)
        {
            return true;
        }
    }
    entry.file_name().to_string_lossy().starts_with('.')
}

/// A path as it is on disk: links followed and, on Windows, short names (`RUNNER~1`) made
/// long. Without the `\\?\` prefix Windows adds, so it reads as typed (`C:\Users\…`).
pub fn real_path(path: &Path) -> Option<PathBuf> {
    let real = std::fs::canonicalize(path).ok()?;
    #[cfg(windows)]
    if let Some(rest) = real.to_str().and_then(|s| s.strip_prefix(r"\\?\"))
        && !rest.starts_with("UNC\\")
    {
        return Some(PathBuf::from(rest));
    }
    Some(real)
}

/// Runs `command` in place of this process. Unix replaces the process (same process id, same
/// terminal); Windows has no such call, so it runs the program, waits, and exits with its code.
/// Returns only if the program could not be started.
pub fn exec(mut command: std::process::Command) -> std::io::Error {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.exec()
    }
    #[cfg(not(unix))]
    match command.status() {
        Ok(status) => std::process::exit(status.code().unwrap_or(1)),
        Err(e) => e,
    }
}

/// Where blockterm's settings are (`keys.json`): `~/.config/blockterm` on Linux,
/// `~/Library/Application Support/blockterm` on macOS, `%APPDATA%\blockterm` on Windows.
pub fn config_dir() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("blockterm"))
}

/// Where blockterm keeps its data: `~/.local/share/blockterm` on Linux,
/// `~/Library/Application Support/blockterm` on macOS, `%LOCALAPPDATA%\blockterm` on Windows.
pub fn data_dir() -> Option<PathBuf> {
    dirs::data_local_dir().map(|d| d.join("blockterm"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_process_is_alive() {
        assert!(process_alive(std::process::id()));
    }
}
