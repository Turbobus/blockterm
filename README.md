# blockterm

**A shell with blocks, an editor-like input box and history that survives restarts, inside the
terminal you already use.** Every command and its output becomes a block, the input box stays at
the bottom and edits like a text field, and everything comes back after a restart. It runs your own shell (zsh, or PowerShell on Windows)
with your own setup, inside any terminal: [Herdr](https://herdr.dev), GNOME Terminal, Windows
Terminal, iTerm2, …

![blockterm demo](docs/images/demo.gif)

## What it does

### Commands become blocks

![Blocks](docs/images/blocks.png)

Each command gets a header with its folder, Git branch, how long it took and, when it failed,
its exit code. Click a block to select it, then copy its output or command, rerun it or edit
it:

![A selected block](docs/images/selected.png)
 The prompt is
gone: the folder and branch sit on the input box instead. Full-screen programs (vim, less,
htop) get the whole screen until they exit.

### An input box that edits like a text editor

Click to place the cursor, select with Shift or the mouse, copy, cut and paste with Ctrl+C,
Ctrl+X and Ctrl+V, undo and redo word by word with Ctrl+Z and Ctrl+Shift+Z, and add lines with
Shift+Enter. Commands are coloured as you type (known commands green, unknown ones red,
strings, variables, paths), and Tab completes file names.

### Suggestions from your history

![Suggestion](docs/images/suggestion.png)

As you type, the newest command from your history that starts the same way shows in grey. →
or End takes all of it, Ctrl+→ one word.

### History search

![History](docs/images/history.png)

↑ opens your history above the input box. Type to filter with fuzzy matching, and Tab changes
where it searches: everywhere, this session, this folder or this project (each with its own
colour). Atuin and zsh history can be imported once with `blockterm import atuin` or
`blockterm import zsh`.

### A folder picker

![Folder picker](docs/images/folders.png)

Click the folder path above the input box (it lights up under the mouse), or press Ctrl+O,
for a file tree opened down to where you are. Browse with the arrow keys or the mouse, or type
a path, and Enter changes folder without leaving a `cd` block behind.

### Nothing is lost when the terminal goes

Blocks are saved as they finish (a running command's output every two seconds) in a local
SQLite database. A new window starts clean; `blockterm --last` brings back the last session
that wasn't closed with `exit`. Inside Herdr, a pane comes back with its own session after a
reboot or crash, and a program that was still running, such as `claude --resume <id>`, is
started again.

### Secrets stay out of the history

API keys, tokens, passwords in URLs and similar are replaced with `[redacted]` before
anything is saved. The screen keeps what you typed for the current session.
`blockterm redact` cleans a store saved before a new rule existed.

### Coding agents

Coding agents (Claude Code, OpenCode, Antigravity, …) run inside blockterm, and their status
(working, waiting for you, done), titles and notifications reach the terminal around it. For
example, in Herdr an agent started in blockterm shows up as an agent in its pane.

## Install

Needs [Rust](https://rustup.rs) 1.88 or newer.

```sh
git clone git@github.com:Turbobus/blockterm.git
cd blockterm
cargo install --path .     # puts blockterm in ~/.cargo/bin
blockterm                  # a fresh session
blockterm --last           # the last session that wasn't closed with exit
```

It runs your shell with your own setup (aliases and plugins all load) plus a small integration
that marks where each command starts and ends:

| OS | Shell | Your setup |
|---|---|---|
| Linux, macOS | zsh (`$SHELL` when it is zsh) | `~/.zshrc` |
| Windows | PowerShell 7 (`pwsh`) if installed, else Windows PowerShell | `$PROFILE` |

Choose another with `--shell <program>`. bash and fish are not supported yet (each needs its
own integration script). Windows support is written but not yet tried on a real machine; see
[DESIGN.md](DESIGN.md#windows-and-macos).

## Keys

| Key | |
|---|---|
| Enter | run |
| Shift+Enter, Alt+Enter | new line |
| ↑ (first line) | history: type to filter, Tab changes scope, ↑/↓ browse, Enter runs, Esc puts back what you typed |
| Tab | complete file and folder names |
| → or End (cursor at the end) | take the grey suggestion (the newest history command starting with what you typed); Ctrl+→ / Alt+F takes one word |
| Ctrl+O, or click the folder path | folder picker: a file tree opened down to the current folder; ↑↓ choose, →/← open and close, letters jump to a name, Tab edits the path, Ctrl+H hidden files, Enter or OK changes folder, Esc or Cancel closes. Double-click opens a folder; a file picks its folder |
| Shift+arrows, Shift+Home/End, Ctrl+A | select |
| Ctrl+C / Ctrl+X / Ctrl+V | copy / cut / paste (Ctrl+C without a selection clears the line) |
| Ctrl+Z / Ctrl+Shift+Z | undo / redo |
| Ctrl+←/→, Ctrl+Backspace/Delete | word moves and deletes |
| Ctrl+L, or `clear` | clear the blocks (also from the saved session) |
| Ctrl+D (empty line) | exit the shell, closing the session |
| PageUp/PageDown, mouse wheel | scroll the blocks |
| Click a block | select it; then Alt+C copy output, Alt+Shift+C copy command, Alt+R rerun, Alt+E edit, Esc |

While a command runs, keys go to it (passwords, `[y/N]`, Ctrl+C); Shift+PageUp/PageDown scroll.
Full-screen programs (vim, less, htop) get the whole screen and every key until they exit.

## Changing keys

Every key above can be changed in `keys.json` in blockterm's config folder
(`~/.config/blockterm` on Linux, `~/Library/Application Support/blockterm` on macOS,
`%APPDATA%\blockterm` on Windows). It names the keys to change in each context; `null` removes
a key's default action:

```json
{
  "input":   { "ctrl-y": "redo", "ctrl-shift-z": null },
  "block":   { "alt-y": "copy-output" },
  "history": { "ctrl-r": "next-mode" }
}
```

The contexts are `input` (the input box), `block` (a selected block), `history` (the history
list), `folders` (the folder picker's tree) and `path` (its path field).

A key is its modifiers and its name joined with `-`: `ctrl-shift-z`, `alt-enter`, `shift-tab`,
`ctrl--` (Ctrl and minus). The modifiers are `ctrl`, `alt` and `shift`; the named keys are
`enter`, `esc`, `tab`, `space`, `backspace`, `delete`, `insert`, `home`, `end`, `pageup`,
`pagedown`, `up`, `down`, `left`, `right` and `f1` to `f12`; any other key is its character
(`a`, `/`, `7`). `blockterm keys` lists
every binding with its action and what it does, and warns about mistakes in the file (blockterm
also shows them when it starts). Changes apply when blockterm starts.

## Where things are kept

Blocks are saved as they finish (a running command's output every two seconds) in
`blocks.db` in blockterm's data folder (`~/.local/share/blockterm` on Linux,
`~/Library/Application Support/blockterm` on macOS, `%LOCALAPPDATA%\blockterm` on Windows),
readable only by you. `--last` restores the latest session that was not ended with `exit`/Ctrl+D
and is not open in another window. Inside Herdr,
blockterm also tells Herdr Core to start `blockterm --resume <session>` in that pane after a
reboot or crash.

## Development

```sh
cargo test
cargo clippy --all-targets
```

How it works is in [DESIGN.md](DESIGN.md). The screenshots and the demo are made by
`tools/demo/make.py`, which runs blockterm in a sandbox with a made-up home folder and an empty
history (Linux, needs `bwrap`, `pyte` and `pillow`; see the script's header).

Formatting and lints are set in `rustfmt.toml` and `Cargo.toml` (`unsafe` is denied outside
`platform.rs`). CI (`.github/workflows/ci.yml`) runs fmt, clippy, tests and a release build on
Linux, macOS and Windows for pull requests, or by hand.

| Module | Does |
|---|---|
| `keymap.rs` | key bindings: actions, contexts, defaults and `keys.json` |
| `main.rs`, `cli.rs` | options, imports, terminal setup |
| `app/` | state and event handling: `input` (keys, mouse), `output` (shell output, blocks, agents), `history`, `file_tree` (folder picker), `pointer` (hover/press/click for buttons) |
| `ui/` | drawing: blocks, input box, history list, folder picker, full-screen programs |
| `shell/` | the shell on a pseudo-terminal; `kind.rs` holds every per-shell difference (start, quoting, `cd`, keywords) |
| `integration/` | the scripts each shell loads to print markers (zsh, PowerShell) |
| `terminal/` | marker scanner (OSC 133/7/7501/7577), `alacritty_terminal` emulator, key encoding, styled lines |
| `blocks.rs` | blocks and the tracker that cuts them out of the emulator |
| `input/` | the input box's text (selection, undo), highlighting, completion, autosuggestions |
| `store/` | SQLite: sessions, blocks, history, size limit and redaction |
| `session.rs` | which session to show; locks |
| `search.rs`, `secrets.rs` | fuzzy history search; secret redaction |
| `platform.rs` | everything OS-specific: process checks, file permissions, data folder |
| `resume.rs`, `herdr.rs` | resume reports (OSC 7577) to and from Herdr |
| `file_tree.rs` | the folder picker's tree: lazy listing, open/close, reveal a typed path |
| `clipboard.rs`, `git.rs`, `event.rs` | clipboard, branch, events |
