//! The shell process on a hidden pseudo-terminal, started with blockterm's integration so it
//! prints block markers. Per-shell details live in [`kind`] and the shell's own module.

mod kind;
mod powershell;
mod zsh;

pub use kind::ShellKind;

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::thread;

use anyhow::Result;
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};

use crate::event::AppEvent;
use crate::terminal::emulator::Size;

pub struct ShellOptions {
    pub program: PathBuf,
    pub cwd: PathBuf,
    pub session_id: String,
    /// Where the integration files are written.
    pub integration_dir: PathBuf,
    /// Where zsh writes the command names it knows; see [`ShellInfo`].
    pub info_file: PathBuf,
    /// Lets programs in the shell send blockterm resume reports (see `resume.rs`).
    pub resume_token: String,
}

/// What the shell reported after loading the person's setup.
#[derive(Debug, Default)]
pub struct ShellInfo {
    pub names: std::collections::HashSet<String>,
}

impl ShellInfo {
    pub fn load(path: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(path).ok()?;
        let mut info = Self::default();
        for line in text.lines() {
            if let Some(name) = line.strip_prefix("name ") {
                info.names.insert(name.to_string());
            }
        }
        Some(info)
    }
}

pub struct Shell {
    master: Box<dyn MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    child: Box<dyn Child + Send + Sync>,
    kind: ShellKind,
}

impl Shell {
    /// Starts the shell; its output arrives as [`AppEvent::Output`], its end as
    /// [`AppEvent::ShellExited`].
    pub fn spawn(options: &ShellOptions, size: Size, events: Sender<AppEvent>) -> Result<Self> {
        crate::platform::load_bundled_conpty();
        let pty = native_pty_system()
            .openpty(pty_size(size))
            .map_err(|e| anyhow::anyhow!("cannot open a pseudo-terminal: {e}"))?;

        let kind = ShellKind::detect(&options.program)?;
        let mut cmd = CommandBuilder::new(&options.program);
        cmd.cwd(&options.cwd);
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env("BLOCKTERM", "1");
        cmd.env("BLOCKTERM_SESSION", &options.session_id);
        cmd.env("BLOCKTERM_INFO_FILE", &options.info_file);
        // Programs report how to resume them to blockterm, not to an outer terminal.
        cmd.env("OSC7577_TOKEN", &options.resume_token);
        cmd.env_remove(crate::cli::RESTORE_INPUT_VAR);
        kind.prepare(&mut cmd, &options.integration_dir)?;

        let child = pty
            .slave
            .spawn_command(cmd)
            .map_err(|e| anyhow::anyhow!("cannot start {}: {e}", options.program.display()))?;
        drop(pty.slave);

        let mut reader = pty
            .master
            .try_clone_reader()
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        let writer = pty
            .master
            .take_writer()
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        thread::Builder::new()
            .name("pty-reader".into())
            .spawn(move || {
                let mut buf = vec![0u8; 64 * 1024];
                loop {
                    match reader.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            if events.send(AppEvent::Output(buf[..n].to_vec())).is_err() {
                                return;
                            }
                        }
                    }
                }
                let _ = events.send(AppEvent::ShellExited);
            })?;

        Ok(Self {
            master: pty.master,
            writer,
            child,
            kind,
        })
    }

    pub fn kind(&self) -> ShellKind {
        self.kind
    }

    pub fn write(&mut self, bytes: &[u8]) -> Result<()> {
        self.writer.write_all(bytes)?;
        self.writer.flush()?;
        Ok(())
    }

    pub fn resize(&self, size: Size) -> Result<()> {
        self.master
            .resize(pty_size(size))
            .map_err(|e| anyhow::anyhow!("{e}"))
    }
}

impl Drop for Shell {
    /// The shell goes when blockterm does (it has no terminal to talk to without it).
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

fn pty_size(size: Size) -> PtySize {
    PtySize {
        rows: size.lines as u16,
        cols: size.columns as u16,
        pixel_width: 0,
        pixel_height: 0,
    }
}
