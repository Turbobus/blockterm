//! zsh: blockterm points `ZDOTDIR` at its own startup files, which load the person's own
//! (`integration/zsh/`) and then print the markers.

use std::path::Path;

use anyhow::{Context, Result};
use portable_pty::CommandBuilder;

const ZSHENV: &str = include_str!("../../integration/zsh/zshenv.zsh");
const ZSHRC: &str = include_str!("../../integration/zsh/zshrc.zsh");

pub(super) fn prepare(cmd: &mut CommandBuilder, integration_dir: &Path) -> Result<()> {
    let dir = integration_dir.join("zsh");
    std::fs::create_dir_all(&dir).with_context(|| format!("cannot create {}", dir.display()))?;
    std::fs::write(dir.join(".zshenv"), ZSHENV)?;
    std::fs::write(dir.join(".zshrc"), ZSHRC)?;
    let user_zdotdir = std::env::var_os("ZDOTDIR")
        .or_else(|| dirs::home_dir().map(Into::into))
        .unwrap_or_default();
    cmd.arg("-i");
    cmd.env("BLOCKTERM_USER_ZDOTDIR", user_zdotdir);
    cmd.env("ZDOTDIR", dir);
    Ok(())
}
