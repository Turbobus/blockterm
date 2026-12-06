//! The command line: options, subcommands (import, redact), and starting the app in the
//! outer terminal.

use std::io::stdout;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;

use anyhow::{Context, Result};
use clap::Parser;
use crossterm::event::{
    DisableBracketedPaste, DisableFocusChange, DisableMouseCapture, EnableBracketedPaste,
    EnableFocusChange, EnableMouseCapture, KeyboardEnhancementFlags, PopKeyboardEnhancementFlags,
    PushKeyboardEnhancementFlags,
};
use crossterm::execute;

use crate::app::{App, Exit, Parts, now_ms};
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
    /// Started by blockterm itself after installing an update: the session continues as it was
    /// (the typed text comes in BLOCKTERM_RESTORE_INPUT).
    #[arg(long, hide = true, requires = "resume")]
    restarted: bool,
    /// Run this command as soon as the shell is ready.
    #[arg(long, value_name = "COMMAND", conflicts_with = "edit")]
    run: Option<String>,
    /// Put this command in the input box, to edit before running it.
    #[arg(long, value_name = "COMMAND")]
    edit: Option<String>,
    /// Run commands for another program (the Herdr menu's runner for a Claude session): report
    /// whether a command runs, finished or failed, so Herdr can show it.
    #[arg(long)]
    runner: bool,
}

/// Carries the input box's text across a restart into an update.
pub const RESTORE_INPUT_VAR: &str = "BLOCKTERM_RESTORE_INPUT";

#[derive(clap::Subcommand)]
enum Command {
    /// Replace secrets in everything already saved with [redacted] (new data is filtered as
    /// it is saved).
    Redact,
    /// List the key bindings (defaults with the changes from keys.json) and where keys.json is.
    Keys,
    /// Size a session's runner row in Herdr (the Herdr taskbar calls this): the session keeps 3/4
    /// of its space, the row 1/4, and the runners share the row equally.
    Arrange {
        session: String,
        runners: Vec<String>,
        /// First give this runner a pane in the row (made below the session if there is none),
        /// in the same write, so it appears at its final size.
        #[arg(long, value_name = "RUNNER", conflicts_with = "remove")]
        add: Option<String>,
        /// First take this runner's pane out of the row (it keeps running), in the same write.
        #[arg(long, value_name = "RUNNER")]
        remove: Option<String>,
    },
    /// Hand a command to the blockterm running in a Herdr terminal (its address, like t5k): it
    /// runs it when its shell is free, or with --edit puts it in its input box.
    Send {
        terminal: String,
        #[arg(long)]
        edit: bool,
        command: String,
    },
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
        Some(Command::Send {
            terminal,
            edit,
            command,
        }) => {
            let request = crate::inbox::Request {
                command,
                run: !edit,
            };
            return crate::inbox::send(&data, &terminal, &request);
        }
        Some(Command::Keys) => unreachable!("handled above"),
        Some(Command::Arrange {
            session,
            runners,
            add,
            remove,
        }) => {
            let done = match (add, remove) {
                (Some(runner), _) => crate::herdr_layout::place(&session, &runner, &runners)?,
                (None, Some(runner)) => crate::herdr_layout::remove(&session, &runner, &runners)?,
                (None, None) => crate::herdr_layout::arrange(&session, &runners)?,
            };
            if !done {
                eprintln!("the layout isn't a session with its runners below it: left as it is");
            }
            return Ok(());
        }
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
    let shell_program = cli
        .shell
        .clone()
        .unwrap_or_else(crate::shell::ShellKind::default_program);
    let info_file = data.join("shell").join(format!("info-{}", session.id));
    let resume_token = crate::resume::new_token();
    let shell = Shell::spawn(
        &ShellOptions {
            program: shell_program.clone(),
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
        data_dir: data.clone(),
        restarted_with_input: cli
            .restarted
            .then(|| std::env::var(RESTORE_INPUT_VAR).unwrap_or_default()),
        runner: cli.runner,
        first_request: match (cli.run, cli.edit) {
            (Some(command), _) => Some(crate::inbox::Request { command, run: true }),
            (None, Some(command)) => Some(crate::inbox::Request {
                command,
                run: false,
            }),
            (None, None) => None,
        },
    })?;
    if let Some(problem) = key_problems.first() {
        app.warn(problem);
    }
    app.resize(columns, lines)?;

    crate::update::spawn(data.clone());
    let mut terminal = setup_terminal()?;
    // Only runners are sent commands (by the Herdr menu).
    if let (true, Ok(terminal)) = (cli.runner, std::env::var("HC_TERMINAL_ID")) {
        crate::inbox::watch(data.clone(), terminal, tx.clone());
    }
    crate::event::spawn_input_reader(tx);
    let result = app.run(&mut terminal, rx);
    restore_terminal();
    match result? {
        Exit::Quit => Ok(()),
        Exit::Restart {
            program,
            session,
            input,
        } => {
            let mut command = std::process::Command::new(&program);
            command
                .args(["--resume", &session, "--restarted", "--shell"])
                .arg(&shell_program)
                .env(RESTORE_INPUT_VAR, input);
            let error = crate::platform::exec(command);
            anyhow::bail!("could not start {}: {error}", program.display())
        }
    }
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
    execute!(
        stdout(),
        EnableMouseCapture,
        EnableBracketedPaste,
        EnableFocusChange
    )?;
    // Lets Shift+Enter and similar reach us distinctly where the terminal supports it.
    if crossterm::terminal::supports_keyboard_enhancement().unwrap_or(false) {
        let pushed = execute!(
            stdout(),
            PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
        );
        KEYBOARD_PUSHED.store(pushed.is_ok(), Ordering::Relaxed);
    }
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore_terminal();
        default_hook(info);
    }));
    Ok(terminal)
}

/// The keyboard mode was turned on, so it must be turned off again (sending the off code to a
/// terminal that never had it can print it as text).
static KEYBOARD_PUSHED: AtomicBool = AtomicBool::new(false);

fn restore_terminal() {
    if KEYBOARD_PUSHED.swap(false, Ordering::Relaxed) {
        let _ = execute!(stdout(), PopKeyboardEnhancementFlags);
    }
    let _ = execute!(
        stdout(),
        DisableBracketedPaste,
        DisableFocusChange,
        DisableMouseCapture,
        crossterm::cursor::SetCursorStyle::DefaultUserShape
    );
    ratatui::restore();
}
