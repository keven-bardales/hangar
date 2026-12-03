# What hangar-next and hangard cost

This page records what the new client and the daemon cost in CPU, memory and wake-ups, measured
on a busy layout, before and after the round of 2026-11-28 that made the idle window idle. It is
the reference for later changes: rerun the measurements and compare.

## How it is measured

`crates/hangar-next/benches/perf.rs` drives the real window state (`App`) against the fake
daemon the UI tests use. It is compiled into the test binary as `app::perf`, because it reads
the window's private state, and it installs a global allocator that counts allocations on the
measuring thread and the heap's live bytes across all threads.

The layout: 50 sessions in the list (a quarter "trabajando", a quarter "te necesita"), six panes
in a 1440x900 window, four of them terminals of 100x30 cells that stream output, one a
400-turn conversation and one the code view. Each frame runs what iced runs for a message: the
update, the subscriptions asked again, the view, its layout and drawing it into the renderer's
layers. Drawing stops at the layers: the GPU upload and the present are not measured.

```text
cargo test -p hangar-next --release perf_ -- --ignored --nocapture --test-threads=1
cargo test -p hangard --release attach_cost -- --ignored --nocapture
```

The numbers below come from a Windows 11 machine shared with other builds (its CPU sat near
100% the whole time), so treat the milliseconds as upper bounds and compare runs on the same
machine. Linux was not measured; nothing in the harness is specific to Windows.

## hangar-next

| What                                             | Before                  | After                     |
| ------------------------------------------------ | ----------------------- | ------------------------- |
| Window rebuilds a second, idle, dots pulsing     | 1                       | 1                         |
| Window rebuilds a second, idle, no dot pulsing   | 1                       | 0.033 (one every 30 s)    |
| Window rebuilds a second, in the background      | 1                       | 0.033                     |
| Window rebuilds a second, minimized              | 1                       | 0                         |
| One idle rebuild                                 | 0.78 ms, 10,191 allocations | 0.66 ms, 9,530 allocations |
| Idle window-thread CPU, no dot pulsing           | 0.078% of a core        | 0.002% of a core          |
| One busy frame (four terminals printed)          | 1.87 ms, 12,939 allocations | 2.20 ms, 12,585 allocations |
| Busy frames a second, in front, 60 Hz screen     | 125                     | 60                        |
| Busy frames a second, in front, 120 Hz screen    | 125                     | 120                       |
| Busy frames a second, behind other windows       | 125                     | at most 60                |
| Busy frames a second, minimized                  | 125                     | 4                         |
| Busy window-thread CPU, 60 Hz screen             | 23.4% of a core         | 10.8% of a core           |
| Busy window-thread CPU, 120 Hz screen            | 23.4% of a core         | 21.6% of a core           |
| Heap with the layout built                       | 9.7 MB                  | 9.7 MB                    |
| Heap with four full scrollbacks                  | 62.9 MB                 | 62.9 MB                   |
| Heap after 3,000 more busy frames                | 62.9 MB, flat           | 62.9 MB, flat             |

The busy-frame time went up between the two runs while its allocations went down; the
difference is the machine's load, not the change. The 354 allocations a busy frame saves come
from the text the previews read, which is now rewritten only for the rows that changed.

What changed:

- **The clock.** It used to wake the window every second whatever was on screen, and every wake
  rebuilds and redraws the whole window. Now `App::tick_every` asks for a tick a second only
  while something on screen changes by the second (a pulsing dot, "No molestar" or its picker,
  a dictation, "Mientras no estabas", the Contexto panel, a daemon that stopped answering, a
  window size waiting to be kept, a CLI request waiting for its turn), every 30 seconds otherwise
  (snoozes that end), and never while the window is minimized.
- **The pulsing dots** sit still while the window is in the background, so they no longer keep
  the clock running there.
- **Resizes** no longer need the clock to notice them: the first resize after the size was kept
  sends one message, and a resize to nothing (how Windows minimizes) marks the window minimized
  without overwriting the size kept.
- **Terminal output pacing follows the screen.** In front, output is drawn once per frame the
  screen shows: 16.7 ms apart on a 60 Hz screen, 8.3 ms on a 120 Hz one. Behind other windows
  it is drawn at most 60 times a second, and while minimized every 250 ms. The 8 ms floor of
  `link::FRAME` stays, so a 144 Hz screen gets 125 frames a second. The rate is read when the
  window starts, gains the keyboard or is resized, from the display mode Windows reports for the
  monitor holding the window (`MonitorFromWindow`, `EnumDisplaySettingsW`); when it says
  nothing, and on Linux for now, the window assumes 60 Hz. The grids keep parsing on the reader
  threads, so nothing is lost; only the redraws wait.
- **The GPU.** iced asks wgpu for the high-performance adapter, which on a laptop with two GPUs
  wakes the discrete one. hangar-next sets `WGPU_POWER_PREF=low` unless it is already set, so
  the integrated GPU draws it. Present mode stays `AutoVsync` (iced's default): no frame is
  drawn faster than the screen shows it, and nothing redraws continuously.
- **Drawings out of sight.** A terminal whose session switches to its conversation or code
  drops its canvas drawing, and a session that leaves the Ctrl+K preview drops the preview's.
- **Logged events.** A tick no longer rebuilds the list's cards unless it brought new events.

### Terminal panes that stopped updating

A pane could freeze on an old screen while its program kept running. Two causes were found
and fixed on 2026-12-02:

- **A frame whose end never arrived.** Claude Code wraps every frame in a synchronized update,
  and the client held its bytes until the end code. When the daemon dropped a slow client's
  8 MiB queue, or the client reconnected mid-frame, the end code was lost and everything after
  it, the reset and the fresh snapshot included, stayed held. The client now draws a held
  update after 150 ms, as the daemon does, and before any reset or size the daemon sends.
- **Resizes while dragging an edge.** Every cell the size changed by went to the daemon, which
  resized the program's terminal, and Claude Code redrew its whole screen each time; a long
  drag could overflow that queue and trigger the lost frame above. The pane now follows the
  drag locally and the daemon hears the size once it held still for 100 ms.

A pane scrolled up into its history while its program keeps printing still rebuilds every
row each frame. Rebuilding only the rows that changed was tried and dropped: alacritty marks
the whole screen damaged on every scroll its output causes, and that full damage cannot be
told apart from the one an alternate screen or a palette change causes, which do need every
row rebuilt. The tests in `screen.rs` pin those cases against a view built from nothing.

### Scrolling that glides

A wheel notch glides over 150 ms (`scroll::Glide`), so for those frames the window draws at the
screen's rate; before the first notch and after the last it asks for no frame at all, which the
UI tests check (`ui_tests_scroll`, `widget_tests`). Measured in release on the same machine,
each glide frame being the events, the update, the view rebuilt and drawn into layers:

| What                                                    | A glide frame | At 60 Hz, while it moves |
| ------------------------------------------------------- | ------------- | ------------------------ |
| Chat list, 60 turns, 1440x900                           | 1.01 ms       | 6.0% of a core           |
| Terminal scrollback, one pane, its 6 row bands repainted | 0.44 ms      | 2.7% of a core           |
| Idle, either of them                                    | no frame      | 0%                       |

```text
cargo test -p hangar-next --release _glide -- --ignored --nocapture --test-threads=1
```

The terminal repaints its row bands on each glide frame, as the touchpad always did, because
the part of a row it has moved is drawn into the cached rows. Translating the cached bands
instead does not work with iced's canvas: a frame clips to its bounds, so the row sliding in at
the edge cannot be drawn under a translation. A notch costs nine such frames.

What the measurements say is still worth doing, and who owns it:

- **The refresh rate on Linux.** Reading it needs the X11 or Wayland output's mode, which
  neither iced nor this code asks for yet, so a 120 Hz Linux screen is paced at 60.
- **About 10,000 allocations per rebuild.** They come from building the view: every label is a
  new `String`, and iced builds the whole tree each time. Fewer rebuilds is the lever that works
  in iced; caching elements across frames is not possible because an `Element` cannot be kept.
- **The conversation's worker** (`src/chat/worker.rs`, owned by the chat unit) watches its
  transcript with a file watcher and a 500 ms safety poll, and sends a message only when
  something changed. Stopping it while minimized from the window's side (dropping its
  subscription) is not done: a worker that starts again sends a reset, which closes every
  folded turn, open diff and preview in that conversation. It needs a pause inside the worker.
- **The code view** polls every 30 ms only while an editor waits on the language server, and
  each request has a deadline, so it stops on its own.

## hangard

| What                                                  | Measured                       |
| ----------------------------------------------------- | ------------------------------ |
| Attach to a session with a full history (120 columns) | 482 KB written in 7.0 ms       |
| Memory of that grid                                   | 13.8 MB (24 bytes a cell)      |
| Memory of 50 such sessions                            | about 690 MB                   |

Every session keeps `SCROLLBACK_LINES` (3,000 since 2026-11-28, was 5,000) lines of history in the daemon, and the client
keeps the same for each session it shows. alacritty allocates history as it fills, so a quiet
session costs little; an agent that printed for an hour costs the full 13.8 MB at 120 columns.
The figures above are for 5,000 lines. At 3,000 a full session costs about 8.3 MB and 50 of
them about 415 MB; chat mode reads the whole conversation from the transcript, so the shorter
terminal history loses nothing of an agent's work.

By reading the code: hangard has no busy loop. Each terminal's thread blocks on the PTY's poller
(with a timeout only while a synchronized update is open), the client writer blocks on its
queue, the file tick runs every 500 ms (a few directory reads), git is asked again every 4 s
but answers from file evidence without a process when nothing changed, and pull requests every
90 s. The daemon's CPU with 50 idle sessions and with 50 streaming ones was not measured: that
needs 50 real programs on PTYs, which this harness does not start.

## Two panes on one session

Each pane that shows a session's terminal keeps its own drawing of the grid (see "A terminal
grid keeps one drawing per pane" in `docs/decisions.md`). Two panes on one session cost two
uploads of its rows instead of one (not measured), and the second pane's bands are drawn on
the CPU when its rows change, as the first pane's are. The editor and the diff view do the
same per place on screen, so "Abrir al lado" costs a second upload of the visible lines. One pane on a session costs the same as before. The supervisor that reopens a crashed
window is a second `hangar-next` process that only waits on the first: no thread wakes, and
its memory was not measured.
