#!/usr/bin/env python3
"""Screenshots and a demo GIF of blockterm for the README, from a made-up home folder.

blockterm runs in a bubblewrap sandbox (Linux) whose home holds only a demo project and an
empty store, so none of your own files, history or settings can show up. Keystrokes are sent
through a pseudo-terminal, the screen is kept by pyte, and frames are drawn with Pillow.

    python3 -m venv /tmp/demo-env && /tmp/demo-env/bin/pip install pyte pillow
    /tmp/demo-env/bin/python tools/demo/make.py [--blockterm target/release/blockterm]

Writes docs/images/*.png and docs/images/demo.gif.
"""

import argparse
import fcntl
import os
import shutil
import struct
import subprocess
import tempfile
import termios
import threading
import time
from pathlib import Path

import pyte
from PIL import Image, ImageDraw, ImageFont

COLUMNS, ROWS = 104, 30
REPO = Path(__file__).resolve().parents[2]
OUT = REPO / "docs" / "images"
FONT_DIR = Path("/usr/share/fonts/truetype/jetbrains-mono")

# Atom One Dark, the theme Herdr ships.
BACKGROUND = "#282c34"
FOREGROUND = "#abb2bf"
PALETTE = {
    "black": "#3f4451", "red": "#e06c75", "green": "#98c379", "brown": "#e5c07b",
    "blue": "#61afef", "magenta": "#c678dd", "cyan": "#56b6c2", "white": "#abb2bf",
    "brightblack": "#5c6370", "brightred": "#be5046", "brightgreen": "#a5e075",
    "brightbrown": "#d19a66", "brightblue": "#4dc4ff", "brightmagenta": "#de73ff",
    "brightcyan": "#4cd1e0", "brightwhite": "#e6e6e6",
}

# Keys as a terminal sends them.
ENTER, ESC, TAB, UP, RIGHT, DOWN = "\r", "\x1b", "\t", "\x1b[A", "\x1b[C", "\x1b[B"
CTRL_O, CTRL_U, CTRL_RIGHT = "\x0f", "\x15", "\x1b[1;5C"


class Screen(pyte.Screen):
    """A pyte screen that answers the program's queries (device attributes) through the pty."""

    def __init__(self, columns, lines, reply):
        super().__init__(columns, lines)
        self.reply = reply

    def write_process_input(self, data):
        self.reply(data)


class Session:
    """blockterm on a pseudo-terminal inside the sandbox."""

    def __init__(self, blockterm: Path, home: Path, cwd: str):
        master, slave = os.openpty()
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", ROWS, COLUMNS, 0, 0))
        self.master = master
        self.lock = threading.Lock()
        self.screen = Screen(COLUMNS, ROWS, lambda data: os.write(master, data.encode()))
        self.stream = pyte.ByteStream(self.screen)
        self.process = subprocess.Popen(
            sandbox(blockterm, home, cwd), stdin=slave, stdout=slave, stderr=slave,
            start_new_session=True,
        )
        os.close(slave)
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        while True:
            try:
                data = os.read(self.master, 65536)
            except OSError:
                return
            if not data:
                return
            with self.lock:
                self.stream.feed(data)

    def send(self, keys: str):
        os.write(self.master, keys.encode())

    def close(self):
        self.process.terminate()
        self.process.wait(timeout=5)


def sandbox(blockterm: Path, home: Path, cwd: str) -> list[str]:
    """A root with the system's programs, a demo home, and nothing else of yours."""
    args = ["bwrap", "--ro-bind", "/usr", "/usr", "--ro-bind", "/etc", "/etc"]
    for link in ["bin", "sbin", "lib", "lib64"]:
        if Path(f"/{link}").exists():
            args += ["--symlink", f"usr/{link}", f"/{link}"]
    args += [
        "--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp", "--dir", "/home",
        "--bind", str(home), "/home/demo",
        "--ro-bind", str(blockterm), "/opt/blockterm/blockterm",
        "--unshare-all", "--hostname", "demo", "--die-with-parent",
        "--chdir", cwd, "--clearenv",
        "--setenv", "HOME", "/home/demo", "--setenv", "USER", "demo",
        "--setenv", "SHELL", "/usr/bin/zsh", "--setenv", "TERM", "xterm-256color",
        "--setenv", "LANG", "C.UTF-8", "--setenv", "PATH", "/opt/blockterm:/usr/bin:/bin",
        "/opt/blockterm/blockterm",
    ]
    return args


def make_home(root: Path) -> None:
    """The demo home: an empty `.zshrc` and a small Git project."""
    (root / ".zshrc").write_text("")
    project = root / "projects" / "acme-api"
    files = {
        "Cargo.toml": '[package]\nname = "acme-api"\nversion = "0.3.0"\nedition = "2024"\n',
        "README.md": "# acme-api\n\nOrders and invoices over HTTP.\n",
        "src/main.rs": "mod db;\nmod routes;\n\nfn main() {\n    routes::serve(\"0.0.0.0:8080\");\n}\n",
        "src/routes.rs": "// TODO: rate limiting\npub fn serve(addr: &str) {\n    println!(\"listening on {addr}\");\n}\n",
        "src/db.rs": "// TODO: connection pool\npub struct Db;\n",
        "tests/orders.rs": "#[test]\nfn creates_an_order() {}\n",
        "docs/api.md": "# API\n",
    }
    for name, text in files.items():
        path = project / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)
    env = {
        "PATH": "/usr/bin:/bin", "HOME": str(root),
        "GIT_AUTHOR_NAME": "Demo", "GIT_AUTHOR_EMAIL": "demo@example.com",
        "GIT_COMMITTER_NAME": "Demo", "GIT_COMMITTER_EMAIL": "demo@example.com",
    }
    git = lambda *a, date="2026-12-01T10:00:00": subprocess.run(  # noqa: E731
        ["git", *a], cwd=project, check=True, capture_output=True,
        env={**env, "GIT_AUTHOR_DATE": date, "GIT_COMMITTER_DATE": date},
    )
    git("init", "-q", "-b", "main")
    for i, message in enumerate(
        ["Start the API", "Add orders", "Store orders in Postgres", "Add invoices"]
    ):
        (project / "CHANGELOG.md").write_text(f"{message}\n")
        git("add", "-A")
        git("commit", "-q", "-m", message, date=f"2026-12-0{i + 1}T10:00:00")
    (project / "src/routes.rs").write_text(files["src/routes.rs"] + "// invoices\n")


class Renderer:
    """Draws the screen as a window with a title bar."""

    SCALE = 2

    def __init__(self):
        size = 14 * self.SCALE
        self.regular = ImageFont.truetype(str(FONT_DIR / "JetBrainsMono-Regular.ttf"), size)
        self.bold = ImageFont.truetype(str(FONT_DIR / "JetBrainsMono-Bold.ttf"), size)
        ascent, descent = self.regular.getmetrics()
        self.cell_w = round(self.regular.getlength("M"))
        self.cell_h = ascent + descent
        self.pad = 14 * self.SCALE
        self.bar = 30 * self.SCALE

    def window_buttons(self, draw: ImageDraw.ImageDraw, width: int):
        """Minimise, maximise and close on the right, as in GNOME (where this is recorded)."""
        s = self.SCALE
        r = 9 * s
        y = self.bar // 2
        icon = "#9da5b4"
        for i, kind in enumerate(["close", "maximise", "minimise"]):
            cx = width - self.pad - r - i * 26 * s
            draw.ellipse([cx - r, y - r, cx + r, y + r], fill="#3a3f4b")
            a = 3.5 * s
            if kind == "close":
                draw.line([cx - a, y - a, cx + a, y + a], fill=icon, width=s + 1)
                draw.line([cx - a, y + a, cx + a, y - a], fill=icon, width=s + 1)
            elif kind == "maximise":
                draw.rectangle([cx - a, y - a, cx + a, y + a], outline=icon, width=s + 1)
            else:
                draw.line([cx - a, y + a, cx + a, y + a], fill=icon, width=s + 1)

    def frame(self, screen: pyte.Screen, cursor: bool = True) -> Image.Image:
        width = COLUMNS * self.cell_w + 2 * self.pad
        height = ROWS * self.cell_h + 2 * self.pad + self.bar
        image = Image.new("RGB", (width, height), "#1e2127")
        draw = ImageDraw.Draw(image)
        draw.rounded_rectangle(
            [0, 0, width - 1, height - 1], radius=12 * self.SCALE, fill=BACKGROUND
        )
        self.window_buttons(draw, width)
        title = "blockterm"
        tw = self.regular.getlength(title)
        draw.text(((width - tw) / 2, self.bar / 2 - self.cell_h / 2), title,
                  fill="#5c6370", font=self.regular)
        top = self.bar + self.pad // 2
        for y in range(ROWS):
            line = screen.buffer[y]
            for x in range(COLUMNS):
                cell = line[x]
                fg = colour_of(cell.fg, FOREGROUND)
                bg = colour_of(cell.bg, None)
                if cell.reverse:
                    fg, bg = bg or BACKGROUND, fg
                px, py = self.pad + x * self.cell_w, top + y * self.cell_h
                if bg:
                    draw.rectangle([px, py, px + self.cell_w, py + self.cell_h], fill=bg)
                if cell.data.strip():
                    font = self.bold if cell.bold else self.regular
                    draw.text((px, py), cell.data, fill=fg, font=font)
                if cell.underscore:
                    uy = py + self.cell_h - 3 * self.SCALE
                    draw.line([px, uy, px + self.cell_w, uy], fill=fg, width=self.SCALE)
        if cursor and not screen.cursor.hidden:
            cx = self.pad + screen.cursor.x * self.cell_w
            cy = top + screen.cursor.y * self.cell_h
            draw.rectangle([cx, cy + 2, cx + self.SCALE, cy + self.cell_h - 2], fill="#e6e6e6")
        return image.resize((width // self.SCALE, height // self.SCALE), Image.LANCZOS)


# The 16 basic colours sent as 256-colour indices, as pyte spells them, to their names.
BASIC_256 = dict(zip(pyte.graphics.FG_BG_256[:16], [
    "black", "red", "green", "brown", "blue", "magenta", "cyan", "white",
    "brightblack", "brightred", "brightgreen", "brightbrown", "brightblue", "brightmagenta",
    "brightcyan", "brightwhite",
]))


def colour_of(name: str, default):
    if name == "default":
        return default
    name = BASIC_256.get(name, name)
    if name in PALETTE:
        return PALETTE[name]
    if len(name) == 6:
        return "#" + name
    return default


class Recorder:
    """Sends keys and keeps frames for the GIF, plus named screenshots."""

    def __init__(self, session: Session, renderer: Renderer):
        self.session = session
        self.renderer = renderer
        self.frames: list[tuple[Image.Image, int]] = []

    def snap(self, ms: int) -> Image.Image:
        with self.session.lock:
            image = self.renderer.frame(self.session.screen)
        self.frames.append((image, ms))
        return image

    def wait(self, seconds: float, hold_ms: int = 0):
        time.sleep(seconds)
        if hold_ms:
            self.snap(hold_ms)

    def press(self, keys: str, hold_ms: int = 700, settle: float = 0.35):
        self.session.send(keys)
        time.sleep(settle)
        self.snap(hold_ms)

    def type(self, text: str, per_char_ms: int = 70):
        for c in text:
            self.session.send(c)
            time.sleep(0.04)
            self.snap(per_char_ms)

    def run(self, command: str, hold_ms: int = 1200, settle: float = 0.8):
        self.type(command)
        self.press(ENTER, hold_ms, settle)

    def click_text(self, text: str, hold_ms: int = 1500):
        """Clicks the first screen row that contains `text` (SGR mouse reports)."""
        with self.session.lock:
            rows = list(self.session.screen.display)
        y = next(i for i, row in enumerate(rows) if text in row)
        x = rows[y].index(text)
        self.session.send(f"\x1b[<0;{x + 1};{y + 1}M\x1b[<0;{x + 1};{y + 1}m")
        time.sleep(0.35)
        self.snap(hold_ms)

    def screenshot(self, name: str):
        time.sleep(0.3)
        image = self.snap(1)
        image.save(OUT / f"{name}.png", optimize=True)
        print("wrote", OUT / f"{name}.png")

    def save_gif(self, path: Path):
        images = [f for f, _ in self.frames]
        durations = [ms for _, ms in self.frames]
        # One palette from frames across the recording keeps colours steady between frames.
        samples = images[:: max(1, len(images) // 12)]
        sheet = Image.new("RGB", (images[0].width * len(samples), images[0].height))
        for i, im in enumerate(samples):
            sheet.paste(im, (i * im.width, 0))
        palette = sheet.quantize(colors=256, method=Image.Quantize.MEDIANCUT)
        frames = [im.quantize(palette=palette, dither=Image.Dither.NONE) for im in images]
        frames[0].save(path, save_all=True, append_images=frames[1:], duration=durations,
                       loop=0, optimize=True, disposal=1)
        print("wrote", path, f"({path.stat().st_size // 1024} KiB, {len(frames)} frames)")


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--blockterm", type=Path, default=REPO / "target/release/blockterm")
    args = parser.parse_args()
    if not args.blockterm.exists():
        raise SystemExit(f"{args.blockterm} not found: cargo build --release first")
    if not shutil.which("bwrap"):
        raise SystemExit("needs bubblewrap (bwrap)")
    OUT.mkdir(parents=True, exist_ok=True)

    with tempfile.TemporaryDirectory(prefix="blockterm-demo-") as tmp:
        home = Path(tmp)
        make_home(home)
        session = Session(args.blockterm.resolve(), home, "/home/demo/projects/acme-api")
        rec = Recorder(session, Renderer())
        try:
            rec.wait(2.5, 800)
            # Blocks: every command and its output, folder, branch, time and exit code.
            rec.run("git log --oneline")
            rec.run("ls src tests")
            rec.run('grep -rn "TODO" src')
            rec.run("cat Cargo.toml")
            rec.run("git status --short", hold_ms=900)
            rec.run("ls missing-folder", hold_ms=1500)
            rec.type('grep -rn "fn " src | wc -l', per_char_ms=60)
            rec.wait(0.3, 1500)
            rec.screenshot("blocks")
            rec.press(CTRL_U, 400)
            # Clicking a block selects it: copy its output or command, rerun it, edit it.
            rec.click_text("cat Cargo.toml")
            rec.screenshot("selected")
            rec.press(ESC, 500)
            # Autosuggestions from history.
            rec.type("git l", per_char_ms=120)
            rec.wait(0.3, 1600)
            rec.screenshot("suggestion")
            rec.press(RIGHT, 1000)
            rec.press(CTRL_U, 400)
            # History search: ↑, type to filter, Tab changes where it searches.
            rec.press(UP, 1000)
            rec.type("ls", per_char_ms=150)
            rec.wait(0.3, 1400)
            rec.screenshot("history")
            rec.press(TAB, 1200)
            rec.press(ESC, 600)
            rec.press(CTRL_U, 400)
            # Folder picker: a file tree opened down to the current folder.
            rec.press(CTRL_O, 1600)
            rec.screenshot("folders")
            rec.press(RIGHT, 1000)
            rec.press(DOWN, 500)
            rec.press(DOWN, 1000)
            rec.press(ENTER, 1500, settle=0.8)
            rec.run("ls", hold_ms=2500)
        finally:
            session.close()
        rec.save_gif(OUT / "demo.gif")


if __name__ == "__main__":
    main()
