# hangar-term: a terminal for Hangar that also runs on Windows

Hangar draws its terminals with VTE, GNOME's terminal widget, and we found no GTK4 build of it for
Windows. This prototype replaces VTE with a GTK4 widget of our own, to learn whether ten agents at
once stay smooth before we port the rest. It does not change Hangar's main crate.

`alacritty_terminal` runs the child and parses its output on its own thread. It uses a Unix PTY on
Linux and ConPTY, the Windows pseudoterminal, on Windows. `src/view.rs` turns each changed row into
GSK nodes, the drawing instructions GTK runs on the GPU. A row that scrolled is the same node at
another height, and any amount of output causes at most one redraw per frame.

## Build on Windows

1. Install [MSYS2](https://www.msys2.org) and open its **UCRT64** shell.
2. Install the tools:

   ```sh
   pacman -Syu
   pacman -S mingw-w64-ucrt-x86_64-{gtk4,rust,pkgconf,gcc} git
   ```

3. In this folder: `cargo test` and then `cargo build --release`.

Run the program from that shell, which has GTK's DLLs on its `PATH`.

`alacritty_terminal` uses `conpty.dll` and `OpenConsole.exe` from Windows Terminal when they are on
`PATH`, and the ConPTY built into Windows otherwise. Measure both: its source says the former has
fixes the built-in one lacks.

## Measure ten panes

```sh
# The built-in load: the same bytes on every run, no tokens spent.
./target/release/hangar-term --bench --panes 10

# Ten real Claudes. This spends tokens once you prompt them.
./target/release/hangar-term --panes 10 --command claude

# The same bench with Claude in place of the load: frame times, CPU and memory. Claude does not
# answer the timed keys, so ignore the key line, and expect numbers typed into the first pane.
./target/release/hangar-term --bench --panes 10 --command claude
```

Run the first one three times and write down every number. A result worth porting has `frame work`
p95 under 4 ms, `frame interval` p95 near one frame (16.7 ms at 60 Hz) and no unanswered keys.
CPU and memory are this process only, not the children.

## Linux measurements

2026-11-24, 10 panes, 20 s, release build, three alternating runs, in a headless GNOME Shell at
60 Hz with GTK's Vulkan renderer. The machine was also in normal use.

| | hangar-term | VTE 0.84 |
|---|---|---|
| Frame work p50, ms | 0.58 to 0.70 | 0.79 to 1.09 |
| Frame work p95, ms | 0.96 to 1.36 | 1.64 to 4.60 |
| Frame work max, ms | 1.63 to 5.57 | 2.59 to 27.53 |
| Frame interval p95, ms | 17.15 to 17.52 | 17.95 to 31.29 |
| Key to frame p50, ms | 9.38 to 9.84 | 8.48 to 10.80 |
| Key to frame p95, ms | 16.62 to 17.02 | 17.58 to 19.22 |
| CPU, % of one core | 5.9 to 6.9 | 6.4 to 11.7 |
| Memory, MiB | 241 | 184 |

Frame work is the main thread's time per frame. Key to frame runs from writing a line to the child
until the frame after its answer is painted, so it includes waiting for the next 60 Hz frame.
Repeat with `--features vte` and `--bench --panes 10 --vte`. These say nothing about Windows.

## Coverage

Checked on Linux by unit tests (`cargo test`), by `--self-test`, which drives a real pane and reads
what the child received, or by looking at a `--shot` image:

- [x] 256 and true color, bold, italic, underline, inverse, dim, strikethrough
- [x] Wide characters, emoji, combining accents, box drawing
- [x] Block cursor, focused and not
- [x] Scrollback (5000 lines) and wheel
- [x] Selecting and copying text
- [x] Bracketed paste; pasted escape characters are removed
- [x] Image paste: saved as PNG and its path typed
- [x] Shift+Enter sends a line feed
- [x] Ctrl, Alt, arrow, Home/End and function keys, application cursor mode
- [x] SGR mouse report bytes, focus events
- [x] Typing returns the view to the bottom

Written, not tested:

- [ ] Dead keys and input methods (real key events are needed)
- [ ] Real mouse input: dragging, double and triple click, middle-click paste, reports to a program
- [ ] Resizing a window while a program runs, and zoom
- [ ] Beam and underline cursors, OSC 52 copy
- [ ] Touchpad scrolling

Missing: clickable links, search, curly underlines, cursor blinking, and kitty keyboard protocol.

### Hangar's shortcuts

Handled here: `Ctrl+Shift+C`, `Ctrl+Shift+V`, `Shift+Enter`, `Ctrl` with `+`, `-` or `0`.
`Shift+PageUp` and `Shift+PageDown` scroll.

The rest act on Hangar's window, which catches them before the terminal, so a port keeps them in
`app.rs`: `F1`, `F11`, `F12`, `Ctrl+B`, `Ctrl+K`, `Ctrl+W` (outside terminals),
`Ctrl+PageUp/PageDown`, the editor's `Ctrl+F`, `Ctrl+H`, `Ctrl+S` and `Escape`, and `Ctrl+Shift`
with A, B, D, E, F, H, I, K, L, M, N, O, P, R, S, T, U, W, X, Y, Up or Down.

## Not verified on Windows

Nothing has run on Windows. The Windows code passes `cargo clippy --target x86_64-pc-windows-gnu`
from Linux, which type-checks it without linking. The GitHub Actions workflow has never run.
Look first at:

- `Shift+Enter`: ConPTY may turn the line feed into a `Ctrl+J` key event before Claude reads it.
- `AltGr` characters (`@`, `\`, `~` on a Spanish keyboard): if GTK reports `Ctrl+Alt`, they would
  be sent as chords.
- The GPU renderer GTK picks (`--bench` prints it) and how emoji and box drawing look.
- The flicker that ConPTY can add by rewriting a program's output.
