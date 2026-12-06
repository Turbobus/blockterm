//! Updates itself. A background thread in every running blockterm checks GitHub for a newer
//! release (at start, then every few hours) and installs it with the release's own installer.
//! One blockterm installs at a time; when it is done it writes `update.json` in the data folder,
//! which every running blockterm watches, so all of them can offer to restart into the new
//! version. Only copies installed by the release installers update (they leave an install
//! receipt); a `cargo install` build never does. `BLOCKTERM_NO_UPDATE=1` turns it off.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

/// How often a running blockterm checks for a newer release.
const CHECK_EVERY: Duration = Duration::from_secs(6 * 60 * 60);
/// A lock older than this was left by a blockterm that died while installing.
const STALE_LOCK: Duration = Duration::from_secs(30 * 60);

/// What was installed: written by the blockterm that installed it, read by all of them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Installed {
    pub version: String,
    /// The new program, to restart into.
    pub path: PathBuf,
}

/// Removes the old program an update left beside this one. On Windows a running program can't
/// be replaced, so the update renames it to `blockterm.exe.previous.exe`; that copy can only go
/// once no blockterm runs from it any more (deleting it fails until then, and is tried again at
/// the next start).
pub fn remove_old_copy() {
    if !cfg!(windows) {
        return;
    }
    if let Ok(exe) = std::env::current_exe() {
        let mut old = exe.into_os_string();
        old.push(".previous.exe");
        let _ = fs::remove_file(old);
    }
}

/// Starts checking and installing in the background (unless turned off).
pub fn spawn(data_dir: PathBuf) {
    remove_old_copy();
    if std::env::var_os("BLOCKTERM_NO_UPDATE").is_some() {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("updater".into())
        .spawn(move || {
            loop {
                if let Some(installed) = check_and_install(&data_dir) {
                    write_installed(&data_dir, &installed);
                }
                std::thread::sleep(CHECK_EVERY);
            }
        });
}

/// The update `update.json` names, when it is newer than this program.
pub fn ready(data_dir: &Path) -> Option<Installed> {
    let text = fs::read_to_string(data_dir.join("update.json")).ok()?;
    let installed: Installed = serde_json::from_str(&text).ok()?;
    is_newer(&installed.version, env!("CARGO_PKG_VERSION")).then_some(installed)
}

/// Installs a newer release, if there is one and no other blockterm is installing.
fn check_and_install(data_dir: &Path) -> Option<Installed> {
    let _lock = InstallLock::take(data_dir)?;
    let mut updater = axoupdater::AxoUpdater::new_for("blockterm");
    // No receipt: not installed by the release installers (a source build); nothing to do.
    updater.load_receipt().ok()?;
    updater.disable_installer_output();
    if !updater.is_update_needed_sync().ok()? {
        return None;
    }
    let result = updater.run_sync().ok()??;
    let program = if cfg!(windows) {
        "blockterm.exe"
    } else {
        "blockterm"
    };
    Some(Installed {
        version: result.new_version.to_string(),
        path: result.install_prefix.join("bin").join(program).into(),
    })
}

fn write_installed(data_dir: &Path, installed: &Installed) {
    let Ok(text) = serde_json::to_string(installed) else {
        return;
    };
    // Written whole and then renamed, so a reader never sees half a file.
    let partial = data_dir.join("update.json.partial");
    if fs::write(&partial, text).is_ok() {
        let _ = fs::rename(&partial, data_dir.join("update.json"));
    }
}

/// `a` is a later version than `b` (`major.minor.patch`; anything after `-` is ignored).
fn is_newer(a: &str, b: &str) -> bool {
    let parse = |v: &str| -> Vec<u64> {
        v.trim_start_matches('v')
            .split(['-', '+'])
            .next()
            .unwrap_or_default()
            .split('.')
            .map(|n| n.parse().unwrap_or(0))
            .collect()
    };
    parse(a) > parse(b)
}

/// A file only one blockterm can create at a time, removed when the install is done.
struct InstallLock {
    path: PathBuf,
}

impl InstallLock {
    fn take(data_dir: &Path) -> Option<Self> {
        let path = data_dir.join("update.lock");
        let stale = fs::metadata(&path)
            .and_then(|m| m.modified())
            .is_ok_and(|at| SystemTime::now().duration_since(at).unwrap_or_default() > STALE_LOCK);
        if stale {
            let _ = fs::remove_file(&path);
        }
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .ok()?;
        Some(Self { path })
    }
}

impl Drop for InstallLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions_by_number() {
        assert!(is_newer("0.10.0", "0.9.9"));
        assert!(is_newer("v1.0.0", "0.99.0"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("0.1.0-beta", "0.1.0"));
    }

    #[test]
    fn reads_an_installed_update_and_locks_one_installer() {
        let dir = std::env::temp_dir().join(format!("blockterm-update-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        assert_eq!(ready(&dir), None);
        let newer = Installed {
            version: "999.0.0".into(),
            path: dir.join("blockterm"),
        };
        write_installed(&dir, &newer);
        assert_eq!(ready(&dir), Some(newer));
        write_installed(
            &dir,
            &Installed {
                version: "0.0.1".into(),
                path: dir.join("blockterm"),
            },
        );
        assert_eq!(ready(&dir), None, "older than this program");

        let first = InstallLock::take(&dir);
        assert!(first.is_some());
        assert!(InstallLock::take(&dir).is_none(), "one at a time");
        drop(first);
        assert!(InstallLock::take(&dir).is_some());
        fs::remove_dir_all(&dir).unwrap();
    }
}
