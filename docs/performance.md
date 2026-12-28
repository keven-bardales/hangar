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
  wakes the discrete one. Until 2026-12-22 hangar-next set `WGPU_POWER_PREF=low`; see
  "Chat scroll and window drawing, 2026-12-22" below for what replaced it. No frame is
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

### Rows painted again only when their cells changed

Since 2026-12-22 an update compares each row it rebuilds with the row the view already holds,
and only the rows whose cells differ have their band of eight rows painted again
(`Screen::update`, `screen.rs`). alacritty marks the whole screen damaged on every scroll its
output causes, also while the view stays still in the history, and Claude Code writes its
prompt rows again on every key; neither now repaints a row that looks the same. An alternate
screen, a palette change or a selection changes the cells, so the comparison catches them
with no special case, and the tests in `screen.rs` still check every update against a view
built from nothing.

A touchpad part way through a row no longer paints the bands either: the pane is drawn by its
own widget (`terminal_view::Terminal`), which moves the cached bands, the cursor and the marks
by the part of a row inside a layer that clips them to the pane. The row coming into view is
drawn each frame over the moved bands, and the scrollbar in a layer of its own that stays put.

Measured in release on the same loaded machine, before and after, each frame being the
events, the update, the view rebuilt and drawn into layers (the GPU work is not measured):

| What                                               | Before                | After                 |
| -------------------------------------------------- | --------------------- | --------------------- |
| Scrolled into the history, a line printed a frame  | 0.92 ms, 6.0 bands    | 0.82 ms, 0 bands      |
| Gliding through the history while it prints        | 1.09 ms, 6.0 bands    | 0.93 ms, 1.8 bands    |
| Terminal glide, nothing printing                   | 0.55 ms, 6.0 bands    | 0.60 ms, 1.8 bands    |
| Typing, Claude Code drawing its prompt again       | 0.44 ms, 1.0 band     | 0.40 ms, 1.0 band     |
| Busy frame, four terminals printing                | 2.98 ms               | 2.78 ms               |

```text
cargo test -p hangar-next --release perf_terminal -- --ignored --nocapture --test-threads=1
```

The bands painted are the reliable number; the milliseconds move with the machine's load by
more than the change. A glide still paints every band on the frames where it crosses a whole
row, because the bands are cut by their place on screen and every row's text moves. What
each band costs on the GPU (the text prepared again for its glyphs) is not measured by the
harness, and is where the saving should show most; typing already painted one band, since
alacritty reports the prompt rows alone there.

### The window while Claude Code works in a terminal, 2026-12-22

`perf_terminal_under_load` feeds one visible pane (127x43 cells at 1440x900) what Claude Code
writes while it works: each update erases its live region (the spinner, the running
subagents, the prompt box) and writes it again after the lines that finished above it, in one
synchronized update. 50 sessions sit in the list and three of them work out of sight, so the
daemon's list arrives again every 30 frames. Every frame is one output batch, as the window
gets it at the screen's rate. The GPU column is a frame rendered and read back less the same
layers rendered and read back again, which leaves the text prepared and the meshes uploaded
for what changed.

| Claude Code doing                       | Window thread | Rows painted | GPU, what changed | Allocations |
| --------------------------------------- | ------------- | ------------ | ----------------- | ----------- |
| The spinner only                        | 1.2 ms        | 8            | 0.1 ms            | 7,066       |
| Streaming, a line an update             | 2.0 ms        | 40           | 0.6 ms            | 8,262       |
| Four subagents, a line every 3 updates  | 1.4 ms        | 24           | 0.3 ms            | 7,592       |
| A diff, three coloured lines an update  | 1.8 ms        | 40           | 0.7 ms            | 8,270       |

Medians of three runs on a machine shared with other builds. Parsing the output on the reader
thread costs 0.02 to 0.06 ms an update. Of the window thread's time, about 0.6 to 1.0 ms is
the whole window's view rebuilt and laid out (the 50 cards included), and 0.1 to 0.9 ms the
update, most of it `Screen::update` building every row again when the output scrolled the
screen. At 60 frames a second the busiest case costs about 16% of a core.

A drawing per row, kept by the row's cells and moved to its new line when output scrolls, was
tried against this measurement: the rows painted fell to 1 to 6 a frame and the allocations by
about 1,500, but the GPU time went up for subagents (0.3 to 0.7 ms) and diffs (0.7 to 1.0 ms),
since every row that moved is a text upload prepared again and a mesh of its own. It was not
kept; see "A terminal paints a row again only when its cells changed" in `docs/decisions.md`.

```text
cargo test -p hangar-next --release perf_terminal_under_load -- --ignored --nocapture --test-threads=1
```

### Scrolling that glides

A wheel notch glides over 150 ms (`scroll::Glide`), so for those frames the window draws at the
screen's rate; before the first notch and after the last it asks for no frame at all, which the
UI tests check (`ui_tests_scroll`, `widget_tests`). Measured in release on the same machine,
each glide frame being the events, the update, the view rebuilt and drawn into layers:

| What                                                    | A glide frame | At 60 Hz, while it moves |
| ------------------------------------------------------- | ------------- | ------------------------ |
| Chat list, 60 turns, 1440x900                           | 1.01 ms       | 6.0% of a core           |
| Terminal scrollback, one pane (bands moved, see above)  | 0.60 ms       | 3.6% of a core           |
| Idle, either of them                                    | no frame      | 0%                       |

```text
cargo test -p hangar-next --release _glide -- --ignored --nocapture --test-threads=1
```

The terminal paints its bands again only on the glide frames that cross a whole row; the
frames between move the bands it has (see "Rows painted again only when their cells changed"
above). A notch costs nine glide frames.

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

## Chat scroll and window drawing, 2026-12-22

Scrolling a conversation stuttered while builds loaded the machine. Each scroll step made the
list report its position, and every report rebuilt and laid out the whole window; the chat also
drew 900 px of turns above and below the viewport.

Measured with `perf_chat_and_terminal` (`chat scroll`: the list pulled 40 px a frame, the view
rebuilt every frame, 1440x900, 150 rounds of conversation, release build, CPU side only):

| What                                           | Before                        | After                         |
| ---------------------------------------------- | ----------------------------- | ----------------------------- |
| One scroll frame, view rebuilt every frame     | 1.49 ms, 6,451 allocations    | 1.05 ms, 4,991 allocations    |
| Layout share of that frame                     | 1.32 ms                       | 0.91 ms                       |

The drop comes from the margin going from 900 px to 300 px (`OVERDRAW` in `app/chat.rs`): fewer
turns are laid out and drawn each frame.

The new `perf_chat_scroll` runs frames as iced does: the view is rebuilt only after a frame
published a message. The list now holds back its position reports while it stays within 100 px
(`REPORT_EVERY`) of the last one it sent, since the margin already covers that, and sends the
newest one 120 ms after the scroll stops. It reports at once when its size changes or when it
crosses an offset the window reacts to (back at the end, the "more below" pill, paging in older
turns).

| Pull per frame | View rebuilds in 150 frames | Cost of a frame, mean (median) |
| -------------- | --------------------------- | ------------------------------ |
| 12 px          | 36                          | 0.30 ms (0.38)                 |
| 40 px          | 97                          | 0.54 ms (0.46)                 |
| 120 px         | 150                         | 0.79 ms (0.86)                 |

Before the change every frame of every row was a rebuild (150 of 150) at the 1.49 ms of the
first table, so a slow scroll costs about a fifth of what it did, a 40 px scroll about a third and a fast one about half.

### Window drawing

- **GPU:** the integrated-GPU default is gone, so iced asks for the high-performance adapter.
  `WGPU_POWER_PREF=low` brings the old behavior back.
- **Present mode:** mailbox on Windows with Direct3D 12 (wgpu supports it there), unless
  `ICED_PRESENT_MODE` is set. A late frame is replaced by the next finished one instead of
  queueing behind a whole refresh.
- **Multisampling:** off unless `HANGAR_MSAA=1`. It only smooths canvas triangles, and costs a
  buffer four times the window's size per frame.
- **Priority:** the window process runs at `ABOVE_NORMAL_PRIORITY_CLASS` on Windows.

None of the four GPU and scheduler settings is measured here: the benchmark has no window, its
renderer takes no multisampling or present mode, and it runs on whatever adapter wgpu picks.
They are kept on the reasoning above and need a check in the running window: scroll a
long conversation while a build runs, and look at terminal cursors and rounded canvas shapes
for jagged edges.

## From a key to its echo, 2026-12-22

`HANGAR_TRACE_LATENCY=1` makes each program log its stretch of the path a key takes, as
`<program>: latency <stage> <ms> ms` on stderr:

| Program         | Stage                                                  |
| --------------- | ------------------------------------------------------ |
| `hangard`       | noting a key waited for the daemon's state lock        |
| `hangard`       | key handed to the terminal, until written to the PTY   |
| `hangard`       | PTY write, until the program's first output after it   |
| `hangard`       | output waited in a client's queue (only above 1 ms)    |
| `hangar-client` | key sent, until the session's first output came back   |
| `hangar-next`   | that output, until the next frame starts               |
| `hangar-next`   | a wheel notch over a terminal, until the next frame    |

`crates/hangar-client/tests/latency.rs` measures the whole trip from the client to its grid
against a scratch `hangard`: it types 40 letters, one at a time, into a bash prompt and times
each until its echo is on the client's grid, in four loads. "Printing" is a Perl script that,
like Claude Code at work, rewrites a spinner line 30 times a second and a streaming line every
third frame.

```sh
cargo build -p hangard
HANGAR_TRACE_LATENCY=1 cargo test -p hangar-client --test latency -- --ignored --nocapture
```

Results on Windows 11 with ConPTY and Git Bash, the machine busy with other agents' builds
(CPU often above 85 %). Key to echo on the client's grid, in milliseconds over 40 keys:

| Load                              | Before p50 | Before p90 | After p50 | After p90 |
| --------------------------------- | ---------- | ---------- | --------- | --------- |
| Idle, 1 session                   | 10.4       | 17.3       | 11.9      | 16.9      |
| 7 other sessions printing         | 13.9       | 38.5       | 10.2      | 17.2      |
| The typed session printing        | 13.3       | 17.5       | 14.0      | 17.3      |
| All 8 printing                    | 20.8       | 121.7      | 12.8      | 18.0      |

The daemon's own timings with all 8 printing: before, a key waited 1 ms at the median, 19.7 ms
at p90 and up to 164 ms between reaching its terminal and being written to the PTY, because
the reader read and parsed output first, under the grid's lock that the survey also takes;
after, 0.06 ms, 0.21 ms and at most 2.5 ms. The rest, about 9 ms at the median and up to 21 ms,
is ConPTY and bash answering, which Hangar does not control. The first key of a run took
0.7 to 1.5 s in both versions, with the daemon's stretch under 21 ms: the time is in ConPTY
or bash's first read, not in Hangar.

## Chat mode while agents work, 2026-12-22

Scrolling a conversation and typing in its box lagged while Claude Code and its subagents
worked, although an idle scroll frame had dropped to about 1 ms. The idle benchmark missed the
cause: a session shown in chat mode keeps its terminal attached behind the chat (the window
reads Claude Code's prompt from it to send a message), and every redraw of Claude Code's
spinner woke the window, which ran `update` and rebuilt and laid out the whole view, chat list
included, up to 60 times a second for a grid nothing drew.

A terminal's output now wakes the window only while a recent view drew its grid
(`screen::Drawn`). Output of a grid no view draws marks it changed and waits: the daemon thread
hands it over at most every 250 ms (`HIDDEN_EVERY` in `app.rs`), so the dialogs, prompt and
dictation the chat reads from that terminal stay that fresh, and `Screen::last_lines` reads the
grid itself while it holds changes the kept text has not caught up with. A grid drawn again
with output it never showed asks for its frame at once.

`perf_chat_under_load` measures it: one pane in chat mode, 40 sessions in the list, 150 rounds
of conversation, and 180 frames of 16.7 ms. Claude Code at work means its spinner redrawn every
frame, a transcript line every 10 frames, its subagents every second, its status line every
two seconds and the session list twice a second with three other sessions changing state.
Release build, CPU side only:

| Under load                         | Before                     | After                      |
| ---------------------------------- | -------------------------- | -------------------------- |
| Typing: messages, rebuilds a second | 97, 60                    | 41, 21                     |
| Typing: window thread busy         | 11.1 %                     | 5.1 %                      |
| Typing: frame with a key, median and p95 | 1.63 ms, 4.58 ms     | 1.29 ms, 4.11 ms           |
| Scrolling: messages, rebuilds a second | 133, 60                | 73, 38                     |
| Scrolling: window thread busy      | 8.9 %                      | 7.2 %                      |

With nothing working the same typing costs 10 rebuilds a second and the same scroll 38, so
under load the window now does about what it does idle plus the transcript's own news.

The same measurement found a second stall: a session list that brought a state worth telling
(another session finished or needs him) cost 8 to 29 ms in `App::tell`, nearly all of it the
Windows toast (registry write, XML, COM) plus the chime and the taskbar flash, on the window's
thread. They now run on a thread of their own (`announce` in `app.rs`), in the order they were
told; the window only decides which notifications are its own. The benchmark keeps them off
(`NO_PROGRAMS`), since a run would show real toasts.

## The phone app, 2026-12-24

Measured in Chromium at 393 px wide with the processor slowed 4 times, 70 ms of delay and 6 Mbps,
38 sessions and a conversation of 60 long messages, against the mock server. Two runs each, and
other work on the machine moves them, so only large differences mean something:

| In milliseconds              | Before     | After     |
| ---------------------------- | ---------- | --------- |
| Open a conversation          | 1827, 3552 | 673, 1516 |
| Open the same one again      | 1277, 1825 | 302, 535  |
| First load                   | 3222, 2901 | 2414, 3804 |
| Open the app again           | 1003, 1120 | 996, 1241 |

Opening a conversation is faster because only its end is drawn first, and the second time it is
already in memory. The first load and opening the app again did not measurably change here.
`docs/phone.md`, "What keeps it quick", lists every change.
