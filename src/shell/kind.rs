//! What differs between the shells blockterm supports: how to start them with the integration,
//! how to quote, how to change folder, and their keywords.

use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use portable_pty::CommandBuilder;

use super::{powershell, zsh};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellKind {
    Zsh,
    PowerShell,
}

impl ShellKind {
    /// The shell a program is, by its file name (`zsh`, `pwsh`, `powershell.exe`, …).
    pub fn detect(program: &Path) -> Result<Self> {
        // Split by hand so Windows paths are read the same on every OS (config, tests).
        let path = program.to_string_lossy().to_lowercase();
        let file = path.rsplit(['/', '\\']).next().unwrap_or_default();
        let name = file.strip_suffix(".exe").unwrap_or(file);
        match name {
            n if n == "zsh" || n.starts_with("zsh-") => Ok(Self::Zsh),
            "pwsh" | "powershell" => Ok(Self::PowerShell),
            _ => bail!(
                "{} is not supported yet: blockterm needs zsh or PowerShell, whose integration \
                 reports where commands start and end",
                program.display()
            ),
        }
    }

    /// The shell to run by default: zsh on Unix (`$SHELL` when it is zsh), PowerShell on
    /// Windows (PowerShell 7 when installed, else Windows PowerShell).
    pub fn default_program() -> PathBuf {
        if cfg!(windows) {
            return if on_path("pwsh.exe") {
                PathBuf::from("pwsh.exe")
            } else {
                PathBuf::from("powershell.exe")
            };
        }
        match std::env::var_os("SHELL").map(PathBuf::from) {
            Some(shell) if matches!(Self::detect(&shell), Ok(Self::Zsh)) => shell,
            _ => PathBuf::from("zsh"),
        }
    }

    /// Adds the arguments, environment and files that load the integration.
    pub fn prepare(self, cmd: &mut CommandBuilder, integration_dir: &Path) -> Result<()> {
        match self {
            Self::Zsh => zsh::prepare(cmd, integration_dir),
            Self::PowerShell => powershell::prepare(cmd, integration_dir),
        }
    }

    /// One argument, quoted for this shell when it needs it.
    pub fn quote(self, arg: &str) -> String {
        let plain = !arg.is_empty()
            && arg
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "_./=:@%+,-".contains(c));
        if plain {
            return arg.to_string();
        }
        match self {
            Self::Zsh => format!("'{}'", arg.replace('\'', "'\\''")),
            Self::PowerShell => format!("'{}'", arg.replace('\'', "''")),
        }
    }

    /// A command line from arguments.
    pub fn command_line(self, argv: &[String]) -> String {
        let line = argv
            .iter()
            .map(|a| self.quote(a))
            .collect::<Vec<_>>()
            .join(" ");
        // PowerShell reads a quoted first word as a string, not a program to run
        // (`'C:\…\claude.exe' --resume x` is a parse error): call it with `&`.
        match self {
            Self::PowerShell if line.starts_with('\'') => format!("& {line}"),
            _ => line,
        }
    }

    /// The command that changes the shell's folder.
    pub fn cd_command(self, dir: &Path) -> String {
        let dir = self.quote(&dir.to_string_lossy());
        match self {
            Self::Zsh => format!("cd -- {dir}"),
            Self::PowerShell => format!("Set-Location -LiteralPath {dir}"),
        }
    }

    /// `cd <dir> && <command>`: run a command in another folder.
    pub fn in_folder(self, dir: &Path, command: &str) -> String {
        match self {
            Self::Zsh => format!("{} && {command}", self.cd_command(dir)),
            Self::PowerShell => format!("{}; {command}", self.cd_command(dir)),
        }
    }

    /// A completed file name as it must be typed (spaces and specials escaped).
    pub fn escape_word(self, word: &str) -> String {
        let (escape, specials) = match self {
            Self::Zsh => ('\\', "\\'\"$`&|;()<>*?[]#!{} \t"),
            Self::PowerShell => ('`', "'\"$`&|;(){}@#, \t"),
        };
        let mut out = String::with_capacity(word.len());
        for c in word.chars() {
            if specials.contains(c) {
                out.push(escape);
            }
            out.push(c);
        }
        out
    }

    /// Words coloured as keywords.
    pub fn keywords(self) -> &'static [&'static str] {
        match self {
            Self::Zsh => &[
                "if", "then", "elif", "else", "fi", "for", "in", "while", "until", "do", "done",
                "case", "esac", "select", "function", "time", "repeat", "coproc", "{", "}", "[[",
                "]]", "!",
            ],
            Self::PowerShell => &[
                "if", "elseif", "else", "foreach", "for", "while", "do", "until", "switch",
                "function", "filter", "param", "begin", "process", "end", "return", "break",
                "continue", "try", "catch", "finally", "throw", "trap", "in", "class", "enum", "{",
                "}",
            ],
        }
    }
}

fn on_path(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|dir| dir.join(program).is_file()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_supported_shells_and_refuses_others() {
        assert_eq!(
            ShellKind::detect(Path::new("/usr/bin/zsh")).unwrap(),
            ShellKind::Zsh
        );
        assert_eq!(
            ShellKind::detect(Path::new("C:\\Program Files\\PowerShell\\7\\pwsh.exe")).unwrap(),
            ShellKind::PowerShell
        );
        assert_eq!(
            ShellKind::detect(Path::new("powershell.exe")).unwrap(),
            ShellKind::PowerShell
        );
        assert!(ShellKind::detect(Path::new("/bin/bash")).is_err());
    }

    #[test]
    fn quotes_and_changes_folder_per_shell() {
        let dir = Path::new("/tmp/it's here");
        assert_eq!(ShellKind::Zsh.cd_command(dir), "cd -- '/tmp/it'\\''s here'");
        assert_eq!(
            ShellKind::PowerShell.cd_command(dir),
            "Set-Location -LiteralPath '/tmp/it''s here'"
        );
        assert_eq!(
            ShellKind::Zsh.command_line(&["claude".into(), "--resume".into(), "a-1".into()]),
            "claude --resume a-1"
        );
        assert_eq!(
            ShellKind::PowerShell.command_line(&["claude".into(), "--resume".into(), "a-1".into()]),
            "claude --resume a-1"
        );
        assert_eq!(
            ShellKind::PowerShell.command_line(&[
                r"C:\Users\j o\.local\bin\claude.exe".into(),
                "--resume".into(),
                "a-1".into()
            ]),
            r"& 'C:\Users\j o\.local\bin\claude.exe' --resume a-1"
        );
        assert_eq!(ShellKind::Zsh.escape_word("my file"), "my\\ file");
        assert_eq!(ShellKind::PowerShell.escape_word("my file"), "my` file");
    }
}
