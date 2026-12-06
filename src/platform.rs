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

/// Windows' own ConPTY (the pseudo-terminal the shell runs on) drops a program's questions to
/// the terminal around blockterm, or answers them itself: Claude Code asking whether Herdr
/// shows agent status (`OSC 7501 ; ?`) never got Herdr's answer, so Herdr didn't see it run.
/// blockterm carries Microsoft's newer ConPTY (`windows/conpty`, as Windows Terminal and Herdr
/// do), which passes them on. This writes it to the data folder (once per version) and loads it,
/// so the `conpty.dll` portable-pty asks for is this one. If that fails, Windows' own is used.
#[cfg(all(windows, target_arch = "x86_64"))]
pub fn load_bundled_conpty() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // Nothing is printed: blockterm already draws the screen, and Windows' own ConPTY works
        // for everything but those questions.
        let _ = try_load_bundled_conpty();
    });
}

#[cfg(not(all(windows, target_arch = "x86_64")))]
pub fn load_bundled_conpty() {}

/// Names the folder the files are written to; see `windows/conpty/README.md`.
#[cfg(all(windows, target_arch = "x86_64"))]
const CONPTY_VERSION: &str = "1.24.260710001";

#[cfg(all(windows, target_arch = "x86_64"))]
fn try_load_bundled_conpty() -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::LibraryLoader::LoadLibraryW;

    const DLL: &[u8] = include_bytes!("../windows/conpty/conpty.dll");
    const HOST: &[u8] = include_bytes!("../windows/conpty/OpenConsole.exe");

    let dir = data_dir()
        .ok_or_else(|| std::io::Error::other("no data folder"))?
        .join("conpty")
        .join(CONPTY_VERSION);
    // conpty.dll starts the console host from `x64\OpenConsole.exe` next to it.
    write_if_different(&dir.join("x64").join("OpenConsole.exe"), HOST)?;
    let dll = dir.join("conpty.dll");
    write_if_different(&dll, DLL)?;

    let wide: Vec<u16> = dll.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: `wide` is a NUL-terminated path that outlives the call. The module is never
    // freed: it stays loaded, so portable-pty's later load of "conpty.dll" finds this one.
    let module = unsafe { LoadLibraryW(wide.as_ptr()) };
    if module.is_null() {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// Writes `bytes` to `path` unless it already holds them. Written beside it and renamed into
/// place, so another blockterm starting at the same moment never loads half a file.
#[cfg(all(windows, target_arch = "x86_64"))]
fn write_if_different(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if std::fs::read(path).is_ok_and(|on_disk| on_disk == bytes) {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let partial = path.with_extension(format!("{}.partial", std::process::id()));
    std::fs::write(&partial, bytes)?;
    let renamed = std::fs::rename(&partial, path);
    if renamed.is_err() {
        let _ = std::fs::remove_file(&partial);
        // Another blockterm may have put the same file there first (and has it open).
        if std::fs::read(path).is_ok_and(|on_disk| on_disk == bytes) {
            return Ok(());
        }
    }
    renamed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_process_is_alive() {
        assert!(process_alive(std::process::id()));
    }
}
