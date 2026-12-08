//! The application: owns the shell, emulator, blocks and input box, and turns events into
//! changes. Drawing lives in `ui`; this module decides what the screen shows.

mod file_tree;
mod history;
mod input;
mod output;
mod pointer;
mod restart;
mod runner;
mod selection;
mod status;

pub use pointer::{ButtonId, Look};
pub use restart::Exit;
pub use selection::{BlockRef, RowRef, TextSelection};

use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

use alacritty_terminal::event::Event as TermEvent;
use anyhow::Result;
use crossterm::event::{
    Event as InputEvent, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent,
    MouseEventKind,
};
use ratatui::DefaultTerminal;
use ratatui::layout::Rect;

use crate::blocks::{Block, ShellState, Tracker, TrackerEvent};
use crate::clipboard::Clipboard;
use crate::event::AppEvent;
use crate::file_tree::FileTree;
use crate::herdr;
use crate::input::complete;
use crate::input::editor::Editor;
use crate::input::highlight::Highlighter;
use crate::input::suggest::{self, Suggester};
use crate::keymap::{Action, Context, Keymap};
use crate::resume;
use crate::search::{self, Match, Mode};
use crate::secrets;
use crate::session::Session;
use crate::shell::{Shell, ShellInfo};
use crate::store::{HistoryFilter, MAX_STORED_LINES, Store};
use crate::terminal::emulator::{Emulator, Size};
use crate::terminal::keys;
use crate::terminal::markers::{Marker, Scanner};
use crate::terminal::styled::plain_text;
use crate::ui::{self, RenderCache};
use pointer::{Outcome, Pointer, contains};

/// How often a running command's output so far is saved.
const LIVE_SAVE_MS: i64 = 2000;
/// History entries fetched when the list opens.
const HISTORY_LIMIT: usize = 500;
/// History entries autosuggestions are taken from.
const SUGGESTION_HISTORY: usize = 10_000;
/// Rows of a running command kept in view (the rest is in the store once it finishes).
pub const LIVE_ROWS: usize = 5000;

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// A short message on the input box's bottom line, until `until` (Unix milliseconds).
pub struct Notice {
    pub text: String,
    pub until: i64,
    /// Something the person did worked (a copy, an update): green, with a tick.
    pub done: bool,
}

/// The history list above the input box (opened with ↑).
pub struct HistoryView {
    pub items: Vec<Match>,
    pub index: usize,
    /// What was typed before opening the list; Esc puts it back.
    pub original: String,
    /// What the list is filtered by; typed while the list is open.
    pub query: String,
    pub mode: Mode,
}

/// A file tree row as drawn, for clicks.
pub struct TreeRowHit {
    pub row: u16,
    pub id: usize,
    /// The column of its open/close arrow.
    pub arrow_col: u16,
    pub is_dir: bool,
}

/// Where things were drawn last frame, for mouse hit-testing.
#[derive(Default)]
pub struct Layout {
    pub blocks: Rect,
    pub input: Rect,
    /// Inner text area of the input box.
    pub input_text: Rect,
    /// For each row of the blocks area: the block row drawn there.
    pub block_rows: Vec<Option<RowRef>>,
    /// History list rows: (screen row, item index).
    pub history_rows: Vec<(u16, usize)>,
    /// The folder picker, its path field (and how far that is scrolled sideways), its rows.
    pub tree: Rect,
    pub tree_field: Rect,
    pub tree_field_scroll: usize,
    pub tree_rows: Vec<TreeRowHit>,
}

pub struct App {
    pub(crate) emu: Emulator,
    pub(crate) tracker: Tracker,
    pub(crate) blocks: Vec<Block>,
    /// Blocks before this index came from an earlier run.
    pub(crate) restored_count: usize,
    pub(crate) editor: Editor,
    pub(crate) history: Option<HistoryView>,
    pub(crate) file_tree: Option<FileTree>,
    /// The last click in the file tree (row, time), to see double clicks.
    last_click: Option<(usize, i64)>,
    pub(crate) pointer: Pointer,
    /// A `cd` blockterm sent for the folder picker: its block is not kept if it succeeded quietly.
    quiet_command: Option<String>,
    /// Rows scrolled up from the bottom; 0 follows new output.
    pub(crate) scroll: usize,
    pub(crate) selected: Option<usize>,
    /// Text selected with the mouse in the blocks.
    pub(crate) text_selection: Option<TextSelection>,
    /// Where a press in the blocks started, and whether it has been dragged since.
    drag: Option<selection::Drag>,
    /// The last press in the blocks (column, row, time, count), to see double and triple clicks.
    clicks: Option<(u16, u16, i64, u8)>,
    /// Where the last click without Shift was: Shift+click selects from there.
    last_press: Option<selection::TextPos>,
    pub(crate) notice: Option<Notice>,
    pub(crate) completions: Vec<String>,
    pub(crate) layout: Layout,
    pub(crate) cache: RenderCache,

    shell: Shell,
    scanner: Scanner,
    store: Store,
    session: Session,
    clipboard: Clipboard,
    live_block_id: Option<i64>,
    last_live_save: i64,
    quit: bool,
    dirty: bool,
    selecting_input: bool,
    pub(crate) highlighter: Highlighter,
    data_dir: std::path::PathBuf,
    /// A newer version that was installed; the input box offers to restart into it.
    pub(crate) update: Option<crate::update::Installed>,
    update_looked_at: i64,
    /// The restart was asked for while a command ran: it happens when the command is done.
    pub(crate) restart_pending: bool,
    exit: Exit,
    /// Started by the Herdr menu to run a session's commands: reports every command's status.
    runner: bool,
    /// The running command's status was reported (so its result is reported too).
    status_sent: bool,
    /// This blockterm's Herdr terminal (`HC_TERMINAL_ID`), whose inbox it reads.
    own_terminal: Option<String>,
    /// Commands to run or put in the input box once the shell is free.
    requests: std::collections::VecDeque<crate::inbox::Request>,
    keymap: Keymap,
    suggester: Suggester,
    info_file: std::path::PathBuf,
    info_loaded: Option<std::time::SystemTime>,
    history_mode: Mode,
    /// Commands from this session as typed, by their redacted (saved) form, so history can give
    /// them back without retyping the secret. Never saved.
    unredacted: std::collections::HashMap<String, String>,
    /// A program in the running command reported an agent status (passed on to the terminal).
    agent_status_sent: bool,
    /// Ctrl+D was pressed once; a second press before this time exits.
    exit_armed_until: i64,
    /// Verifies programs' resume reports.
    resume_token: String,
    /// From the last run: what to start again once the shell is ready.
    pending_resume: Option<(Vec<String>, Option<String>)>,
}

/// The outer terminal's cursor: a bar in the input box, the program's own shape otherwise.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CursorShapeWanted {
    Bar,
    Program(alacritty_terminal::vte::ansi::CursorShape, bool),
}

pub struct Parts {
    pub shell: Shell,
    pub emu: Emulator,
    pub store: Store,
    pub session: Session,
    pub info_file: std::path::PathBuf,
    pub resume_token: String,
    pub keymap: Keymap,
    pub data_dir: std::path::PathBuf,
    /// Started by a restart into an update: no "restored session" divider, and this text goes
    /// back into the input box.
    pub restarted_with_input: Option<String>,
    pub runner: bool,
    /// From `--run`/`--edit`: handled once the shell is ready.
    pub first_request: Option<crate::inbox::Request>,
}

impl App {
    pub fn new(parts: Parts) -> Result<Self> {
        let pending_resume = parts.session.resume.clone();
        let keywords = parts.shell.kind().keywords();
        let blocks = if parts.session.restored {
            parts.store.blocks(&parts.session.id)?
        } else {
            Vec::new()
        };
        // After a restart into an update the blocks continue as if nothing happened.
        let restored_count = if parts.restarted_with_input.is_some() {
            0
        } else {
            blocks.len()
        };
        let mut editor = Editor::default();
        if let Some(input) = &parts.restarted_with_input {
            editor.set_text(input);
        }
        // After a restart into an update, say that it worked.
        let notice = parts.restarted_with_input.as_ref().map(|_| Notice {
            text: format!("Updated to blockterm {}", env!("CARGO_PKG_VERSION")),
            until: now_ms() + 6000,
            done: true,
        });
        let cwd = parts.session.cwd.clone();
        let suggester = Suggester::new(
            parts
                .store
                .history(&HistoryFilter::All, SUGGESTION_HISTORY)?
                .into_iter()
                .map(|e| e.command),
        );
        herdr::report_resume(&parts.session.id, &cwd);
        Ok(Self {
            emu: parts.emu,
            tracker: Tracker::new(cwd),
            blocks,
            restored_count,
            editor,
            history: None,
            file_tree: None,
            last_click: None,
            pointer: Pointer::default(),
            quiet_command: None,
            scroll: 0,
            selected: None,
            text_selection: None,
            drag: None,
            clicks: None,
            last_press: None,
            notice,
            completions: Vec::new(),
            layout: Layout::default(),
            cache: RenderCache::default(),
            shell: parts.shell,
            scanner: Scanner::default(),
            store: parts.store,
            session: parts.session,
            clipboard: Clipboard::new(),
            live_block_id: None,
            last_live_save: 0,
            quit: false,
            dirty: true,
            selecting_input: false,
            highlighter: Highlighter::for_keywords(keywords),
            update: crate::update::ready(&parts.data_dir),
            data_dir: parts.data_dir,
            update_looked_at: now_ms(),
            restart_pending: false,
            exit: Exit::Quit,
            runner: parts.runner,
            status_sent: false,
            own_terminal: std::env::var("HC_TERMINAL_ID").ok(),
            requests: parts.first_request.into_iter().collect(),
            keymap: parts.keymap,
            suggester,
            info_file: parts.info_file,
            info_loaded: None,
            history_mode: Mode::default(),
            unredacted: std::collections::HashMap::new(),
            agent_status_sent: false,
            exit_armed_until: 0,
            resume_token: parts.resume_token,
            pending_resume,
        })
    }

    pub fn run(
        mut self,
        terminal: &mut DefaultTerminal,
        events: Receiver<AppEvent>,
    ) -> Result<Exit> {
        while !self.quit {
            if self.dirty {
                terminal.draw(|frame| ui::draw(frame, &mut self))?;
                self.update_cursor_shape();
                self.dirty = false;
            }
            let tick: i64 = if self.tracker.state() == ShellState::Running {
                250
            } else {
                1000
            };
            // Wake when the notice is due to go too, so it goes on time.
            let wait = self
                .notice
                .as_ref()
                .map_or(tick, |n| (n.until - now_ms()).clamp(1, tick));
            match events.recv_timeout(Duration::from_millis(wait as u64)) {
                Ok(event) => {
                    self.handle(event)?;
                    // Take everything already queued before drawing again.
                    for event in events.try_iter().take(512) {
                        self.handle(event)?;
                    }
                }
                Err(RecvTimeoutError::Timeout) => self.on_tick(),
                Err(RecvTimeoutError::Disconnected) => break,
            }
            // After every event too: a stream of them (mouse moves, output) never times out.
            self.expire_notice();
        }
        self.session.release();
        Ok(std::mem::replace(&mut self.exit, Exit::Quit))
    }

    fn handle(&mut self, event: AppEvent) -> Result<()> {
        match event {
            AppEvent::Output(bytes) => self.on_output(&bytes)?,
            AppEvent::Input(input) => self.on_input(input)?,
            AppEvent::Inbox => self.check_inbox(),
            AppEvent::ShellExited => {
                self.store.close_session(&self.session.id, now_ms())?;
                self.quit = true;
            }
        }
        self.dirty = true;
        Ok(())
    }

    fn on_tick(&mut self) {
        self.look_for_update(now_ms());
        self.check_inbox();
        if self.tracker.state() == ShellState::Running {
            self.dirty = true; // the running duration
            self.save_live_block(false);
            self.announce_long_command();
        }
    }

    fn expire_notice(&mut self) {
        if self.notice.as_ref().is_some_and(|n| n.until <= now_ms()) {
            self.notice = None;
            self.dirty = true;
        }
    }

    pub fn resize(&mut self, columns: u16, lines: u16) -> Result<()> {
        let size = Size {
            columns: columns.max(2) as usize,
            lines: lines.max(2) as usize,
        };
        self.emu.resize(size);
        self.shell.resize(size)?;
        self.cache.clear();
        // Its rows are wrapped differently at the new width.
        self.text_selection = None;
        Ok(())
    }

    /// Full-screen programs and running commands get keys as typed; the input box otherwise.
    fn passthrough(&self) -> bool {
        self.emu.alt_screen() || self.tracker.state() == ShellState::Running
    }

    /// Reads what zsh reported after loading the person's setup (again when it changes).
    fn load_shell_info(&mut self) {
        let modified = std::fs::metadata(&self.info_file)
            .and_then(|m| m.modified())
            .ok();
        if modified.is_none() || modified == self.info_loaded {
            return;
        }
        if let Some(info) = ShellInfo::load(&self.info_file) {
            self.info_loaded = modified;
            self.highlighter.set_names(info.names);
        }
    }

    fn update_cursor_shape(&self) {
        use alacritty_terminal::vte::ansi::CursorShape;
        use crossterm::cursor::SetCursorStyle;
        let wanted = if self.passthrough() {
            let style = self.emu.cursor_style();
            CursorShapeWanted::Program(style.shape, style.blinking)
        } else {
            CursorShapeWanted::Bar
        };
        // Said on every redraw, not only when it changes: a terminal can reset it (a new split,
        // a pane given later), and it is only a few bytes.
        let command = match wanted {
            CursorShapeWanted::Bar => SetCursorStyle::BlinkingBar,
            CursorShapeWanted::Program(CursorShape::Beam, true) => SetCursorStyle::BlinkingBar,
            CursorShapeWanted::Program(CursorShape::Beam, false) => SetCursorStyle::SteadyBar,
            CursorShapeWanted::Program(CursorShape::Underline, true) => {
                SetCursorStyle::BlinkingUnderScore
            }
            CursorShapeWanted::Program(CursorShape::Underline, false) => {
                SetCursorStyle::SteadyUnderScore
            }
            CursorShapeWanted::Program(_, true) => SetCursorStyle::BlinkingBlock,
            CursorShapeWanted::Program(_, false) => SetCursorStyle::DefaultUserShape,
        };
        let _ = crossterm::execute!(std::io::stdout(), command);
    }

    fn notify(&mut self, text: &str) {
        self.notice = Some(Notice {
            text: text.to_string(),
            until: now_ms() + 2000,
            done: false,
        });
    }

    /// Copies `text` and says so: "✓ Copied 3 lines", or what it was ("✓ Copied command").
    fn copy(&mut self, text: &str, what: Option<&str>) {
        self.clipboard.copy(text);
        let lines = text.lines().count();
        let what = match what {
            Some(what) => what.to_string(),
            None if lines > 1 => format!("{lines} lines"),
            None => {
                let chars = text.chars().count();
                format!("{chars} character{}", if chars == 1 { "" } else { "s" })
            }
        };
        self.notice = Some(Notice {
            text: format!("✓ Copied {what}"),
            until: now_ms() + 2000,
            done: true,
        });
    }

    /// A problem worth reading (a mistake in keys.json), shown for longer than a notice.
    pub fn warn(&mut self, text: &str) {
        self.notice = Some(Notice {
            text: text.to_string(),
            until: now_ms() + 10_000,
            done: false,
        });
    }
}

/// The character a key types, if it only types: no Ctrl or Alt (Ctrl+Alt is AltGr on Windows,
/// which types characters such as `@` and `{`).
fn typed_char(key: KeyEvent) -> Option<char> {
    let ctrl_alt = KeyModifiers::CONTROL | KeyModifiers::ALT;
    match key.code {
        KeyCode::Char(c) if !key.modifiers.intersects(ctrl_alt) => Some(c),
        KeyCode::Char(c) if key.modifiers.contains(ctrl_alt) && cfg!(windows) => Some(c),
        _ => None,
    }
}
