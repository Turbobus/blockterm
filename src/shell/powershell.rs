//! PowerShell (7 or Windows PowerShell): blockterm starts it without its profile and
//! dot-sources its own script, which loads the profile and then prints the markers
//! (`integration/powershell/blockterm.ps1`).

use std::path::Path;

use anyhow::{Context, Result};
use portable_pty::CommandBuilder;

use super::kind::ShellKind;

const SCRIPT: &str = include_str!("../../integration/powershell/blockterm.ps1");

pub(super) fn prepare(cmd: &mut CommandBuilder, integration_dir: &Path) -> Result<()> {
    let dir = integration_dir.join("powershell");
    std::fs::create_dir_all(&dir).with_context(|| format!("cannot create {}", dir.display()))?;
    let script = dir.join("blockterm.ps1");
    std::fs::write(&script, SCRIPT)?;
    // Dot-sourced, so the profile's functions and aliases end up in the session's scope.
    let load = format!(
        ". {}",
        ShellKind::PowerShell.quote(&script.to_string_lossy())
    );
    cmd.args(["-NoLogo", "-NoProfile", "-NoExit", "-Command", &load]);
    Ok(())
}
