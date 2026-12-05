//! The command line: options, subcommands (import, redact), and starting the app in the
//! outer terminal.

use std::io::stdout;
use std::path::PathBuf;
use std::sync::mpsc;

use anyhow::{Context, Result};
use clap::Parser;
use crossterm::event::{
    DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
    KeyboardEnhancementFlags, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use crossterm::execute;

use crate::app::{App, Parts, now_ms};
use crate::keymap::Keymap;
use crate::session::{Choice, Session};
use crate::shell::{Shell, ShellOptions};
use crate::store::Store;
use crate::terminal::emulator::{Emulator, Size};

#[derive(Parser)]
#[command(
    version,
    about = "A shell with blocks and a real input box, inside any terminal"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
    /// Restore the latest session that was not closed and is not open elsewhere (by default
    /// every start is a new session).
    #[arg(long, conflicts_with = "resume")]
    last: bool,
    /// Accepted for older scripts; a new session is the default.
    #[arg(long, hide = true)]
    new: bool,
    /// Restore this session (Herdr uses this after a reboot).
    #[arg(long, value_name = "SESSION")]
    resume: Option<String>,
    /// The shell to run (default: $SHELL when it is zsh, else zsh).
    #[arg(long)]
    shell: Option<PathBuf>,
}

#[derive(clap::Subcommand)]
enum Command {
    /// Replace secrets in everything already saved with [redacted] (new data is filtered as
    /// it is saved).
    Redact,
    /// List the key bindings (defaults with the changes from keys.json) and where keys.json is.
    Keys,
    /// Copy command history from Atuin or a zsh history file into blockterm's history.
    Import {
        #[command(subcommand)]
        source: ImportSource,
    },
}

#[derive(clap::Subcommand)]
enum ImportSource {
    /// Atuin's database (default ~/.atuin/data/history.db, else ~/.local/share/atuin/history.db).
    Atuin { path: Option<PathBuf> },
    /// A zsh history file (default $HISTFILE, else ~/.zsh_history).
    Zsh { path: Option<PathBuf> },
}

/// Runs blockterm with the process's command line.
pub fn run() -> Result<()> {
    let cli = Cli::parse();
    let keys_file = crate::platform::config_dir()
        .context("no config directory")?
        .join("keys.json");
    let (keymap, key_problems) = Keymap::load(&keys_file);
    if let Some(Command::Keys) = cli.command {
        println!("Key bindings ({}):\n", keys_file.display());
        print!("{}", keymap.describe());
        for problem in key_problems {
            eprintln!("warning: {problem}");
        }
        return Ok(());
    }
    let data = crate::platform::data_dir().context("no data directory")?;
    let store = Store::open(&data.join("blocks.db"))?;
    match cli.command {
        Some(Command::Import { source }) => return import(&store, source),
        Some(Command::Keys) => unreachable!("handled above"),
        Some(Command::Redact) => {
            let (history, blocks) = store.redact_all()?;
            println!("Redacted secrets in {history} history entries and {blocks} blocks.");
            return Ok(());
        }
        None => {}
    }
    let start_dir = std::env::current_dir()
        .ok()
        .and_then(|p| p.to_str().map(String::from))
        .unwrap_or_else(|| "/".into());
    // A new terminal starts clean; Herdr resumes a pane's own session with --resume.
    let choice = match (cli.last, cli.resume) {
        (_, Some(id)) => Choice::Resume(id),
        (true, None) => Choice::Latest,
        (false, None) => Choice::New,
    };
    let session = Session::open(&store, &data.join("locks"), choice, &start_dir, now_ms())?;
    store.enforce_limit(
        crate::store::MAX_STORE_BYTES,
        crate::store::SHRINK_TO_BYTES,
        &session.id,
        now_ms(),
    )?;
    // A restored session continues in its folder, if that still exists.
    let cwd = if std::path::Path::new(&session.cwd).is_dir() {
        session.cwd.clone()
    } else {
        start_dir
    };

    let (columns, lines) = crossterm::terminal::size().unwrap_or((80, 24));
    let size = Size {
        columns: columns.max(2) as usize,
        lines: lines.max(2) as usize,
    };
    let (tx, rx) = mpsc::channel();
    let info_file = data.join("shell").join(format!("info-{}", session.id));
    let resume_token = crate::resume::new_token();
    let shell = Shell::spawn(
        &ShellOptions {
            program: cli
                .shell
                .unwrap_or_else(crate::shell::ShellKind::default_program),
            cwd: PathBuf::from(&cwd),
            session_id: session.id.clone(),
            integration_dir: data.join("shell"),
            info_file: info_file.clone(),
            resume_token: resume_token.clone(),
        },
        size,
        tx.clone(),
    )?;
    let mut app = App::new(Parts {
        shell,
        emu: Emulator::new(size),
        store,
        session,
        info_file,
        resume_token,
        keymap,
    })?;
    if let Some(problem) = key_problems.first() {
        app.warn(problem);
    }
    app.resize(columns, lines)?;

    let mut terminal = setup_terminal()?;
    crate::event::spawn_input_reader(tx);
    let result = app.run(&mut terminal, rx);
    restore_terminal();
    result
}

fn import(store: &Store, source: ImportSource) -> Result<()> {
    let home = dirs::home_dir().context("no home directory")?;
    let (name, added) = match source {
        ImportSource::Atuin { path } => {
            let path = path.unwrap_or_else(|| {
                [
                    home.join(".atuin/data/history.db"),
                    home.join(".local/share/atuin/history.db"),
                ]
                .into_iter()
                .find(|p| p.is_file())
                .unwrap_or_else(|| home.join(".atuin/data/history.db"))
            });
            ("Atuin", store.import_atuin(&path)?)
        }
        ImportSource::Zsh { path } => {
            let path = path
                .or_else(|| std::env::var_os("HISTFILE").map(PathBuf::from))
                .unwrap_or_else(|| home.join(".zsh_history"));
            ("zsh", store.import_zsh(&path)?)
        }
    };
    println!("Imported {added} new commands from {name}.");
    Ok(())
}

fn setup_terminal() -> Result<ratatui::DefaultTerminal> {
    let terminal = ratatui::init(); // raw mode, alternate screen, panic hook that restores
    execute!(stdout(), EnableMouseCapture, EnableBracketedPaste)?;
    // Lets Shift+Enter and similar reach us distinctly where the terminal supports it.
    if crossterm::terminal::supports_keyboard_enhancement().unwrap_or(false) {
        let _ = execute!(
            stdout(),
            PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
        );
    }
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore_terminal();
        default_hook(info);
    }));
    Ok(terminal)
}

fn restore_terminal() {
    let _ = execute!(
        stdout(),
        PopKeyboardEnhancementFlags,
        DisableBracketedPaste,
        DisableMouseCapture,
        crossterm::cursor::SetCursorStyle::DefaultUserShape
    );
    ratatui::restore();
}
