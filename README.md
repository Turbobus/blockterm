# blockterm

A Warp-style shell that runs inside any terminal (Herdr, GNOME Terminal, …): every command and
its output becomes a block, the input box stays at the bottom, and everything comes back after a
restart. See [DESIGN.md](DESIGN.md) for how it works.

## Run

```sh
cargo build --release
./target/release/blockterm          # a fresh session
./target/release/blockterm --last   # the last session that wasn't closed with `exit`
```

Or install it on your PATH: `cargo install --path .` (to `~/.cargo/bin/blockterm`).

It runs your shell with your own setup (aliases and plugins all load) plus a small integration
that marks where each command starts and ends:

| OS | Shell | Your setup |
|---|---|---|
| Linux, macOS | zsh (`$SHELL` when it is zsh) | `~/.zshrc` |
| Windows | PowerShell 7 (`pwsh`) if installed, else Windows PowerShell | `$PROFILE` |

Choose another with `--shell <program>`. bash and fish are not supported yet (they need their
own integration script).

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
| Ctrl+Z / Ctrl+Y | undo / redo |
| Ctrl+←/→, Ctrl+Backspace/Delete | word moves and deletes |
| Ctrl+L, or `clear` | clear the blocks (also from the saved session) |
| Ctrl+D (empty line) | exit the shell, closing the session |
| PageUp/PageDown, mouse wheel | scroll the blocks |
| Alt+↑/↓ or click | select a block; then Alt+C copy output, Alt+Shift+C copy command, Alt+R rerun, Alt+E edit, Esc |

While a command runs, keys go to it (passwords, `[y/N]`, Ctrl+C); Shift+PageUp/PageDown scroll.
Full-screen programs (vim, less, htop) get the whole screen and every key until they exit.

## Restoring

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

Formatting and lints are set in `rustfmt.toml` and `Cargo.toml` (`unsafe` is denied outside
`platform.rs`). CI (`.github/workflows/ci.yml`) runs fmt, clippy, tests and a release build on
Linux, macOS and Windows for pull requests, or by hand.

| Module | Does |
|---|---|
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
