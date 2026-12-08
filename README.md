# blockterm

**A shell with blocks, an editor-like input box and history that survives restarts, inside the
terminal you already use.** Every command and its output becomes a block, the input box stays at
the bottom and edits like a text field, and everything comes back after a restart. It runs your own shell (zsh, or PowerShell on Windows)
with your own setup, inside any terminal: [Herdr](https://herdr.dev), GNOME Terminal, Windows
Terminal, iTerm2, …

![blockterm demo](docs/images/demo.gif)

## Install

**Linux and macOS:**

```sh
curl -fsSL https://github.com/Turbobus/blockterm/releases/latest/download/blockterm-installer.sh | sh
```

**Windows** (PowerShell):

```powershell
irm https://github.com/Turbobus/blockterm/releases/latest/download/blockterm-installer.ps1 | iex
```

Then open a new terminal and run `blockterm`. On Linux, install zsh first if you don't have it
(`sudo apt install zsh` or `sudo dnf install zsh`); macOS and Windows already have the shell it
needs.

```sh
blockterm           # a new session
blockterm --last    # bring back the last session that wasn't closed with exit
```

**Optional:** bring your old command history along with `blockterm import zsh`, or
`blockterm import atuin` if you used Atuin.

blockterm keeps itself up to date (see [Updates](#updates)); to build it yourself, see
[Build from source](#build-from-source).

## What it does

### Commands become blocks

![Blocks](docs/images/blocks.png)

Each command gets a header with its folder, Git branch, how long it took and, when it failed,
its exit code. Click a block to select it, then copy its output or command, rerun it or edit
it. The selected block is shaded:

![A selected block](docs/images/selected.png)

Select any text in the blocks with the mouse and copy it with Ctrl+C: drag over it,
double-click a word (a path or URL counts as one), triple-click a whole line, and Shift+click
to extend. A selection can run over several blocks; drag past the edge and the blocks scroll.
Ctrl+C copies it even while a command runs, instead of interrupting it.

The prompt is gone: the folder and branch sit on the input box instead. Output keeps its
colours and columns (tab-aligned output such as `ls` lines up). Full-screen programs (vim,
less, htop) get the whole screen until they exit.

### An input box that edits like a text editor

Click to place the cursor, select with Shift or the mouse, copy, cut and paste with Ctrl+C,
Ctrl+X and Ctrl+V, undo and redo word by word with Ctrl+Z and Ctrl+Shift+Z, and add lines with
Shift+Enter. Commands are coloured as you type (known commands green, unknown ones red,
strings, variables, paths), and Tab completes file names.

### Suggestions from your history

![Suggestion](docs/images/suggestion.png)

As you type, the newest command from your history that starts the same way shows in grey. →
or End takes all of it, Ctrl+→ or Alt+→ (Option+→ on macOS) one word.

### History search

![History](docs/images/history.png)

↑ opens your history above the input box. Type to filter with fuzzy matching, and Tab changes
where it searches: everywhere, this session, this folder or this project (each with its own
colour). Atuin and zsh history can be imported once with `blockterm import atuin` or
`blockterm import zsh`.

### A folder picker

![Folder picker](docs/images/folders.png)

Click the folder path above the input box (it lights up under the mouse and darkens while
pressed), or press Ctrl+O, for a file tree opened down to where you are. It starts at `/`, or
at the drives on Windows, and shows folders first, then files. Browse with the arrow keys or
the mouse, type a few letters to jump to a name, or type a path in the field on top; Enter or
OK changes folder without leaving a `cd` block behind. Hidden files appear with Ctrl+H; the
folders on the way to where you are always show, even hidden ones.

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

## Keys

| Key | |
|---|---|
| Enter | run |
| Shift+Enter, Alt+Enter | new line |
| ↑ (first line) | history: type to filter, Tab changes scope, ↑/↓ browse, Enter runs, Esc puts back what you typed |
| Tab | complete file and folder names |
| → or End (cursor at the end) | take the grey suggestion (the newest history command starting with what you typed); Ctrl+→, Alt+→ or Alt+F takes one word |
| Ctrl+O, or click the folder path | folder picker: a file tree opened down to the current folder; ↑↓ choose, →/← open and close, letters jump to a name, Tab edits the path, Ctrl+H hidden files, Enter or OK changes folder, Esc or Cancel closes. Double-click opens a folder; a file picks its folder |
| Shift+arrows, Shift+Home/End, Ctrl+A | select |
| Ctrl+C / Ctrl+X / Ctrl+V | copy / cut / paste (Ctrl+C without a selection clears the line) |
| Ctrl+Z / Ctrl+Shift+Z | undo / redo |
| Ctrl+←/→ or Alt+←/→ (Option on macOS), Ctrl+Backspace/Delete | word moves and deletes |
| Ctrl+L, or `clear` | clear the blocks (also from the saved session) |
| Ctrl+D (empty line) | exit the shell, closing the session |
| PageUp/PageDown, mouse wheel | scroll the blocks |
| Click a block | select it; then Alt+C copy output, Alt+Shift+C copy command, Alt+R rerun, Alt+E edit, Esc |
| Drag, double-click, triple-click in the blocks | select text, a word, a line; Shift+click extends; Ctrl+C copies, Esc clears |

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
(`a`, `/`, `7`).

`blockterm keys` lists every binding with its action and what it does, and warns about mistakes
in the file (blockterm also shows them when it starts). Changes apply when blockterm starts.

Things to know per system:

- **macOS:** some keys may need changing to feel right. Ctrl+←/→ switches desktops by default,
  Option only acts as Alt in Terminal.app when "Use Option as Meta key" is on, and Cmd
  shortcuts go to the terminal app rather than to blockterm (pasting still works; Cmd can't be
  bound).
- **Windows:** AltGr (Ctrl+Alt) types characters such as `@` and `{` as usual.
- **Inside another program's keys:** the terminal around blockterm can keep a key for itself,
  and then blockterm never sees it. In Herdr, for example, Alt+←/→ move between panes. Free
  the key in that terminal's settings (in Herdr's `keys.json`, give it the action `terminal`
  in the `terminal` section) or pick another key here.

## Where things are kept

Blocks are saved as they finish (a running command's output every two seconds) in
`blocks.db` in blockterm's data folder (`~/.local/share/blockterm` on Linux,
`~/Library/Application Support/blockterm` on macOS, `%LOCALAPPDATA%\blockterm` on Windows),
readable only by you. `--last` restores the latest session that was not ended with `exit`/Ctrl+D
and is not open in another window. Inside Herdr,
blockterm also tells Herdr Core to start `blockterm --resume <session>` in that pane after a
reboot or crash.

## Updates

blockterm keeps itself up to date. Every running blockterm checks for a new version when it
starts and every few hours, and installs it in the background. A green notice then appears on
the input box; click it to restart into the new version, and the session comes back as it was:
the blocks, the folder and what you were typing (if a command is running, the restart waits for
it to finish). Set `BLOCKTERM_NO_UPDATE=1` to turn this off. Copies built from source don't
update themselves.

## Which shell it runs

blockterm runs your shell with your own setup (aliases and plugins all load) plus a small
integration that marks where each command starts and ends:

| OS | Shell | Your setup |
|---|---|---|
| Linux, macOS | zsh (`$SHELL` when it is zsh) | `~/.zshrc` |
| Windows | PowerShell 7 (`pwsh`) if installed, else Windows PowerShell | `$PROFILE` |

Choose another with `--shell <program>`. bash and fish are not supported yet (each needs its
own integration script).

blockterm is used day to day on Linux. On macOS and Windows it builds and passes all its tests
(checked by CI), but it has not been used there by a person yet, so expect rough
edges and please report them (see [DESIGN.md](DESIGN.md#windows-and-macos) for what differs).
On Windows, Herdr can also run its terminals in WSL; then you install the Linux version inside
WSL.

## Build from source

<details>
<summary>Steps for Linux, macOS and Windows</summary>

1. Install the tools to build it:

   | | Run |
   |---|---|
   | Ubuntu, Debian | `sudo apt install build-essential git zsh` |
   | Fedora | `sudo dnf install gcc git zsh` |
   | macOS | `xcode-select --install` (this includes Git) |
   | Windows | `winget install Git.Git`, then [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) with "Desktop development with C++" |

2. Install Rust (1.88 or newer) from [rustup.rs](https://rustup.rs), then open a new terminal.
3. Build and install:

   ```sh
   git clone https://github.com/Turbobus/blockterm.git
   cd blockterm
   cargo install --path .
   ```

To update, run `git pull` and `cargo install --path .` again in that folder.

</details>

## Development

```sh
cargo test
cargo clippy --all-targets
```

How it works is in [DESIGN.md](DESIGN.md). The screenshots and the demo are made by
`tools/demo/make.py`, which runs blockterm in a sandbox with a made-up home folder and an empty
history (Linux, needs `bwrap`, `pyte` and `pillow`; see the script's header). They don't
update by themselves: run the script again and commit the images when the look changes.

Formatting and lints are set in `rustfmt.toml` and `Cargo.toml` (`unsafe` is denied outside
`platform.rs`). CI (`.github/workflows/ci.yml`) runs fmt, clippy, tests and a release build on
Linux, macOS and Windows for pull requests, or by hand (`gh workflow run CI`).

| Module | Does |
|---|---|
| `keymap.rs` | key bindings: actions, contexts, defaults and `keys.json` |
| `update.rs`, `app/restart.rs` | checking for and installing updates; the green notice and the restart into the same session |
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
| `platform.rs` | everything OS-specific: process checks, file permissions, hidden files, real paths, config and data folders |
| `resume.rs`, `herdr.rs` | resume reports (OSC 7577) to and from Herdr |
| `file_tree.rs` | the folder picker's tree: lazy listing, open/close, reveal a typed path |
| `clipboard.rs`, `git.rs`, `event.rs` | clipboard, branch, events |

## Licence

MIT; see [LICENSE](LICENSE).
