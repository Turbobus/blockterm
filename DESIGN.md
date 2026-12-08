# blockterm — design

A shell with blocks that runs inside any terminal, like Claude Code does: one program
that draws the whole screen. It runs zsh on a hidden pseudo-terminal, turns every
command and its output into a block, keeps an input box fixed at the bottom, and
saves blocks so they survive a reboot.

Working name; rename with `gh repo rename`.

## Goals

- Blocks: each command with its output (colours kept), folder, git branch, exit code
  and duration, in one scrollable list.
- Output appears the moment the shell writes it.
- An input box at the bottom that edits like a GUI text field: click to place the
  cursor, Shift+arrows select, Ctrl+C/X/V, Ctrl+Z/Y, Shift+Enter for a new line,
  ↑ for history.
- Full-screen programs (vim, less, htop, ssh, Claude Code) work exactly as in a
  normal terminal.
- Blocks are saved and shown again after a restart.
- Works in Herdr and in any other terminal. Linux first, macOS and Windows designed
  in from the start (no Linux-only shortcuts), tested later.

Not goals for v1: AI features, sync between machines, sharing blocks, a plugin system.

## Building blocks

| Part | Crate | Why |
|---|---|---|
| Terminal emulator | `alacritty_terminal` 0.26 | The core of Alacritty, also behind Zed's terminal: the grid with scrollback. |
| Pseudo-terminal | `portable-pty` 0.9 | Unix ptys and Windows ConPTY behind one API (from WezTerm). |
| Escape-code parser | `vte` 0.15 (comes with the above) | Feeds the emulator. |
| Screen, keys, mouse | `ratatui` 0.30 + `crossterm` 0.29 | Cross-platform, including Windows Terminal. |
| Input box | own widget, or `ratatui-textarea` if it fits ratatui 0.30 | Decided in M3. |
| Storage | `rusqlite` 0.43 (bundled SQLite) | One file, no server. |
| History | own table in the store, fuzzy search like Atuin's | Atuin and zsh history can be imported once (`blockterm import`). |

## How it works

```
your terminal (Herdr pane, any terminal)
└─ blockterm  (crossterm: raw mode, alternate screen, mouse)
   ├─ PTY reader thread ── bytes ──► marker scanner ──► vte ──► alacritty Term (grid)
   │                                     │
   │                                     └─ OSC 133 / OSC 7 events ──► block tracker
   ├─ UI thread: draws blocks + live block + input box (ratatui), handles keys/mouse
   └─ store: SQLite, one row per finished block
```

### The shell and its markers

blockterm starts zsh with its own `ZDOTDIR`, whose `.zshrc` first sources the
person's real `~/.zshrc` (keys, plugins all still load) and then adds hooks
that print invisible markers, the same scheme VS Code and Ghostty use:

| When | Marker | Meaning |
|---|---|---|
| prompt starts | `OSC 133;A` | prompt text follows (hidden in blocks view) |
| prompt ends | `OSC 133;B` | the shell waits for input |
| command starts | `OSC 133;C` | output follows |
| command ends | `OSC 133;D;<exit>` | exit code |
| folder changes | `OSC 7;file://host/path` | for the block header |

The emulator ignores these codes, so blockterm reads the byte stream itself, picks the
markers out (a small state machine, split-safe across reads) and passes all bytes on
to the emulator unchanged.

### Blocks

- On `C`, the tracker notes the emulator's absolute line (scrollback + cursor row):
  the block's output starts there. The command text is what blockterm sent.
- While the command runs, the live block is drawn straight from the emulator's grid,
  so output shows at once.
- On `D`, the block's lines are copied out of the grid with their colours and
  attributes into a finished block (and the store). From then on it no longer
  depends on the emulator's scrollback or on resizes.
- Commands typed into zsh some other way (Tab completion handed to zsh, see below)
  still produce markers, so they become blocks too.

### Sending a command

Enter in the input box writes the text to the pseudo-terminal: plain text plus `\r`,
or bracketed paste for multi-line commands. zsh runs it as if typed, so aliases
and functions all behave normally.

### Full-screen programs

When the emulator switches to its alternate screen (`TermMode::ALT_SCREEN`), blockterm
hides blocks and input and draws the emulator's grid over the whole screen, sending
every key and (if the program asks) mouse event straight to the program. When the
program leaves the alternate screen, the blocks view comes back. Programs that
take over the screen without the alternate screen (some progress bars, `top -b`) stay
in their live block.

### Input box

- Click places the cursor; Shift+arrows, Shift+Home/End select; Ctrl+A select all.
- Ctrl+C copies a selection; without one, it sends Ctrl+C (interrupt) to a running
  command, or clears the input.
- Every key goes through `keymap.rs`: an action per context (input, block, history, folders,
  path), with defaults that `keys.json` in the config folder can change.
- Ctrl+X, Ctrl+V, Ctrl+Z, Ctrl+Shift+Z (redo), Ctrl+←/→, Ctrl+Backspace/Delete.
- Shift+Enter / Alt+Enter: new line. Enter: run.
- ↑ on the first line: history list (own store, Atuin-style search) above the box, filled into the box as
  you move (your agreed behaviour from the Herdr bar); Enter runs, Esc restores.
- Tab: v1 completes file and folder names itself; zsh's full completion system is
  a later question.
- Autosuggestions as zsh-autosuggestions does them: the newest history command that starts
  with the text is shown grey after the cursor (only with the cursor at the end). →/End take
  it, Ctrl+→/Alt+F one word. Redacted commands are never suggested; this session's commands
  are suggested as typed (memory only).
- The folder path above the box is a button (hover lights it up and underlines it, pressing
  darkens it, release over it clicks). It opens the folder picker, a JetBrains-style file
  tree from `/` (the drives on Windows) opened down to the current folder, with a path field
  on top and OK/Cancel. Choosing sends a quiet `cd` (or `Set-Location`) whose block is dropped
  when it succeeds.
- While a command runs, typing goes to the command (passwords, `[y/N]`), and the
  input box shows what is running.

### Mouse

- Wheel scrolls the block list; click a block to select it; buttons on a selected
  block: copy command, copy output, rerun.
- Drag selects text in the blocks (double-click a word, triple-click a line, Shift+click
  extends); Ctrl+C copies it, also while a command runs. The selection is kept by block,
  rendered row and column, so it stays on its text while output scrolls; a long line that
  wraps copies as one line.

### Storage

`~/.local/share/blockterm/blocks.db` (platform data dir), one table of
blocks:

| column | |
|---|---|
| id, session | |
| command | text |
| output | lines with colour runs (compact JSON, compressed if large) |
| cwd, git_branch | |
| exit_code | |
| started_at, finished_at | |

On start, the previous session's blocks (per folder, configurable count) are shown
above a "restored" divider. Output is capped per block (e.g. 10,000 lines) with a note
when cut.

### Herdr

It is an ordinary program in a pane. blockterm reports `blockterm --resume <session>`
to Herdr (OSC 7577), so Herdr reopens the same session after a reboot; a program still
running then (e.g. `claude --resume <id>`, reported to blockterm the same way) is started
again. Agent status (OSC 7501), titles and notifications pass through to Herdr, and
blockterm answers the agents' 7501 query as Herdr would.
blockterm moves its own working directory with the shell (Herdr reads a pane's folder
from the process) and sends OSC 7 for other terminals, so new tabs and splits open where
you are.

### Windows and macOS

- Everything OS-specific sits in `platform.rs` (process checks, file permissions, data
  folder); everything shell-specific in `shell/kind.rs` (how to start the shell with its
  integration, quoting, `cd`, keywords, escaping completed names).
- Windows runs PowerShell with `integration/powershell/blockterm.ps1`: it loads `$PROFILE`,
  wraps `prompt` to print `133;D`, `7` and `133;A/B`, and wraps `PSConsoleHostReadLine`
  (PSReadLine) to print `133;C` when a command is sent. Folder reports name the drive
  (`file://PC/C:/Users/x`), read back as `C:\Users\x`.
- The pseudo-terminal is ConPTY (Windows 10 1809 or later); keys and mouse come from
  crossterm, which only reports key releases on Windows, and those are ignored.
- On x86_64 that ConPTY is Microsoft's newer one, carried inside blockterm.exe
  (`windows/conpty`, written to `%LOCALAPPDATA%\blockterm\conpty\<version>` and loaded before
  the shell starts, `platform::load_bundled_conpty`). Windows' own drops a program's questions
  to the outer terminal or answers them itself, so Claude Code never got Herdr's answer to
  `OSC 7501 ; ?` and Herdr didn't see it run. If writing or loading it fails, Windows' own is used.
- File name completion uses `\` and drive letters on Windows; the folder picker's tree starts at
  the drives, and hidden files also include those with the hidden attribute.
- Herdr runs on Windows in two ways. Native terminals run PowerShell, so they use the Windows
  build and the PowerShell integration. With "Run your terminals in WSL" (Settings ›
  Machines), terminals are Linux, so the Linux build runs inside WSL, with zsh.
- Not checked on a real Windows machine yet: CI builds and tests there, but the PowerShell
  integration and ConPTY output have only been read, not run.

### Releases and updates

- Pushing a version tag (`v0.1.0`) runs `.github/workflows/release.yml`, made by cargo-dist
  (`dist-workspace.toml`): it builds Linux and macOS (x86_64 and ARM) and Windows, and puts them
  on a GitHub release with a shell and a PowerShell installer.
- `update.rs`: a thread in every running blockterm checks for a newer release at start and every
  six hours and installs it with the release's installer (axoupdater, using the install receipt
  the installers leave; a source build has none, so it never updates). A lock file keeps it to
  one installer at a time. When done it writes `update.json` in the data folder; every running
  blockterm looks at it every 30 seconds.
- On Windows a running program can't be overwritten: axoupdater renames it to
  `blockterm.exe.previous.exe` first and deletes that copy once the old program has exited.
- The green notice on the input box is a button (hover fills it, pressed darkens it). Clicking
  it ends blockterm and starts the new program with `--resume <session> --restarted`; the typed
  text goes along in `BLOCKTERM_RESTORE_INPUT`. Unix replaces the process (same process id, so
  Herdr sees no change); Windows runs the new program and waits for it. If a command is running,
  the restart waits until it finishes. The shell starts fresh in the session's folder.
- Updates can only be downloaded once the repository is public (the installer is fetched
  without a login).

## Security

- No network, no server in v1.
- Untrusted output goes through `alacritty_terminal`; keep it current.
- `cargo audit` in CI (scheduled, not on every push), Dependabot for crates.
- The store holds command output, which can contain secrets printed to the terminal:
  file mode 600, a command to clear it, and a size cap.

## Milestones (each one usable and tested before the next)

1. **M0 Passthrough:** zsh on a pseudo-terminal, emulator, full-screen drawing of its
   grid, keys and resize forwarded. Behaves like a plain terminal inside blockterm.
   Proves the emulator, drawing and input path.
2. **M1 Blocks:** shell integration, marker scanner, block tracker, blocks view with
   colours, simple input box, Enter sends.
3. **M2 Full-screen switching:** alternate-screen detection, raw passthrough and back.
4. **M3 Input and history:** the full editing keys, mouse in the box, Atuin history.
5. **M4 Store:** SQLite, restore on start.
6. **M5 Polish:** block actions (copy, rerun), search in blocks, themes, settings file.

Later: Windows/PowerShell, macOS testing, option 2 (Herdr mod drawing the same blocks
over a local WebSocket, which the probe showed works at ~6 ms delay).

## Decisions (2026-12-05)

1. Restoring: everything from the last session comes back (not per folder). Inside Herdr via
   `--resume` from Herdr Core; elsewhere the latest unclosed session is restored on start.
2. zsh's prompt is hidden. A block's header shows the command in bold, with folder, branch and
   duration in grey on the right (terminals cannot draw smaller text).
3. No licence while the repo is private.
