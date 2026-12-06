# ConPTY for Windows

Microsoft's ConPTY (`conpty.dll` and its console host `OpenConsole.exe`), from the NuGet package
[Microsoft.Windows.Console.ConPTY](https://www.nuget.org/packages/Microsoft.Windows.Console.ConPTY)
1.24.260710001, x64 (`runtimes/win-x64/native/conpty.dll` and
`build/native/runtimes/x64/OpenConsole.exe`). MIT licensed, see `LICENSE`; the source is
[microsoft/terminal](https://github.com/microsoft/terminal).

blockterm.exe carries both files (`platform::load_bundled_conpty`) and runs the shell on them
instead of Windows' own ConPTY, which drops a program's questions to the terminal around
blockterm or answers them itself: Claude Code asking whether Herdr shows agent status
(`OSC 7501 ; ?`) never got Herdr's answer, so Herdr didn't see Claude running.

| File | SHA-256 |
|---|---|
| `conpty.dll` | `39fba2713e2495117b1591ae8c32a3b904bea7aa66069cf7815e2844c76d75d8` |
| `OpenConsole.exe` | `b7fd936c2668b87b9ecf7b3366dc6568afc1c6f981874cba3e955a1c35cf8160` |

To update: take both files from a newer package, change the version here and `CONPTY_VERSION`
in `src/platform.rs` (it names the folder they are written to).
