# Architecture

Hangar is two programs. `hangard`, the session daemon, owns every terminal: it runs the shells,
reads their output, keeps the session list and answers the `hangar` command. `hangar-next`, the
window, draws what the daemon reports with iced on the GPU and sends back what the user types.
Closing or crashing the window ends no session.

## Crates

The repository is a Cargo workspace with no root package.

| Crate           | What it holds                                                          |
| --------------- | ---------------------------------------------------------------------- |
| `hangar-core`   | Every module that needs no window: config, state, git, chat, control, phone, platform, the terminal session. |
| `hangar-proto`  | The socket protocol between the daemon and its clients.                |
| `hangard`       | The daemon; see "The session daemon" below and `docs/daemon.md`.       |
| `hangar-client` | What a window uses to talk to the daemon, with no toolkit in it.       |
| `hangar-cli`    | The `hangar` command (its binary is built as `hangar-cli` and installed as `hangar`). |
| `hangar-next`   | The window.                                                            |
| `hangar-chat`   | A session's conversation as the window and the daemon show it.         |
| `hangar-editor`, `hangar-files`, `hangar-lsp` | The code view: editor, file index and language servers. |
| `hangar-view`   | An artifact's HTML in the system webview, as a window of its own.      |

Paths below starting with `core/` are under `crates/hangar-core/src/`.

| File            | Responsibility                                                  |
| --------------- | --------------------------------------------------------------- |
| `core/status.rs`  | The four states and the state file a hook writes per session.    |
| `core/view.rs`    | Filtering and ordering the session list.                        |
| `core/files.rs`   | Reading a directory, git status, patches, and what is readable. |
| `core/notify.rs`  | What is worth telling the user, and the list of it.             |
| `core/links.rs`   | Ticket keys in a branch or title, and the URLs for them.        |
| `core/pr.rs`      | The pull request of a worktree, from `gh pr view --json`.        |
| `core/git.rs`     | Lists and creates worktrees by running the `git` command.       |
| `core/config.rs`  | Loads, seeds and saves `~/.config/hangar/config.json`.          |
| `core/theme.rs`   | The colour scheme the editor and every patch pane read.         |
| `core/context.rs` | An agent's last lines, filtered out of its terminal screen.     |
| `core/palette.rs` | What `Ctrl+K` offers and how it is ranked.                      |
| `core/session_links.rs` | A session's pull requests, tickets and artifacts: recognising them, matching a search, reading new ones from a transcript. |
| `core/chat.rs`    | A session's conversation, read from Claude Code's transcript.   |
| `core/phone.rs`   | The phone client's HTTP server, and the page it serves.         |
| `core/control.rs` | The files agent commands and the window exchange; `control/cli.rs` runs the commands. |
| `core/turn.rs`    | The queue agents wait in before changing what is on screen.     |
| `core/accounts.rs`| Which Claude account a session belongs to, and the filter by it. |
| `core/platform.rs`| What differs between Windows and Unix; `platform/process.rs` and `platform/recorder.rs`. |
| `core/terminal.rs`| `Launch`, the scrollback size, and the PTY session (`terminal/session.rs`), keys, glide and colours. |
| `core/ids.rs`     | The millisecond clock and fresh pane ids.                       |
| `core/pane.rs`    | What a session's shell runs (`launch`, `restore_command`) and how its state is decided. |

Every module in `hangar-core` stays free of any toolkit so it can be unit tested and called from
worker threads. `view.rs` is where that pays off: it orders and filters `Candidate` values, a
plain description of a session, so all five sort modes and both filters are tested without a
window.

## The window

`hangar-next` is an iced application (`crates/hangar-next/src/app.rs`). One `App` value holds all
state; `update` changes it in answer to a `Message`, and `view` draws it again from scratch, so no
widget keeps state of its own that could drift from it. Slow work never runs in `update`: it runs
on a thread or a subscription and comes back as a message.

`App::subscription` lists the sources of those messages:

- **The daemon** (`daemon_stream`): the shared `hangar-client` on a thread of its own, handing the
  window everything that arrived since the last batch in one message, so a session streaming
  output costs one update and one redraw per batch. Batches are paced to one per frame of the
  screen; the first output after a key, its echo, ends that wait (`hangar_client::Echoes`), so
  typing is drawn on the next frame however fast a session streams.
- **Local files** (`local_stream`): the config and the transcripts, sent only when they changed.
- **`gh` and `git`** (`slow_stream`): pull requests and branches, every `Prs::EVERY`.
- **The clock** (`tick_stream`): once a second only while something on screen counts time, and
  not at all while the window is minimized and nothing waits on it.
- **Each open conversation** (`chat::worker`), **each code view** and **each browser view**.

The window's tests drive the real `view` and `update` through iced's headless simulator
(`app/ui_tests*.rs`), clicking, typing and scrolling as a user would.

## Session state

A session is in one of four states: *trabajando*, *te necesita*, *listo* or *en pausa*.
`pane::decide` takes everything the daemon reads about a session and settles it in this order, as a function
with no terminal behind it so the whole table is unit tested:

1. **Paused** when the user paused it. His decision outranks anything the agent says.
2. **Done** when the shell ended or failed to start.
3. **The state held while a prompt is being typed.** Typing echoes into the terminal, so the
   guess in step 4 called a session *trabajando* letter by letter and the card changed under a
   prompt that had not been sent. The first key holds whatever the card said; `Enter` releases
   it, and a prompt abandoned half written releases it after two minutes.
4. **Whatever the agent reported**, read from
   `~/.local/state/hangar/status/<HANGAR_PANE_ID>`, which a Claude Code hook writes through
   `hangar status`. See [hooks](hooks.md).
5. Otherwise **guessed from the screen**: *working* when it changed in the last 2.5 seconds,
   because Claude Code redraws its spinner continuously; *needs you* when the bell rang;
   *done* otherwise.

Step 5 is a fallback, not the design. It cannot tell a session waiting for an answer from one
that finished, which is why step 4 exists.

The daemon reads these signals from each terminal's reader thread: output, the bell and the
shell's exit. It calls `pane::decide` and sends the state to every window.

## Launching an agent

Each pane runs `/bin/bash -i -c "<command>; exec bash -i"` in its worktree. The interactive
shell loads `~/.bashrc`, where the user's `claude` function asks which account to use and
lowers the CPU priority. When the agent exits, the pane keeps a shell. The pane adds
`HANGAR_PANE_ID` (so `hangar rename` knows which pane to rename), `TERM=xterm-256color` and
`COLORTERM=truecolor` to the environment, and unsets every `CLAUDE_*` marker it inherited.

It launches in two steps. The daemon reads `panes[]` from the config and keeps every restored
session asleep: it spawns the shell (`pane::launch`) only when the session is opened, by a click
on its card, by typing into it or by an agent command. Reopening Hangar costs nothing, and no
conversation resumes until it is read. A new session is spawned at once. Clearing the state file
belongs to that spawn, which is what leaves a sleeping session showing the state its hook last
reported.

Closing a pane sends `SIGHUP` to the shell's process group, like closing a terminal tab.

## Worktrees

`git::scan` runs `git worktree list --porcelain` per repo, and reuses the answer until the repo's
`HEAD`, `config` or `worktrees/*/{HEAD,gitdir}` change. The first entry is the main
checkout; bare entries and paths that no longer exist are skipped.

`git::add_worktree` replaces spaces in the branch name with dashes, uses the part after the
last `/` as the folder name, fetches `origin`, and creates the worktree at
`<workspaces_dir>/<repo>/<folder>`. An existing branch is checked out; a new one starts
from `origin/HEAD`, or from `HEAD` when the remote has no default branch.

## What reads git, and from where

| Module          | Runs                                                      |
| --------------- | --------------------------------------------------------- |
| `files.rs`      | `status --porcelain`, and the walk behind quick open      |
| `vcs.rs`        | `log`, `show`, `merge-base`, `diff`, `ls-files --others`  |
| `search.rs`     | `rg`, or `git grep` when there is no `rg` binary          |
| `symbols.rs`    | nothing: it reads the files themselves                     |

Every one of them is free of any toolkit and unit tested against literal command output, and
every caller runs them off the window's thread.

## The phone client is a second thread with two mailboxes

`core/phone.rs` listens on `127.0.0.1` on its own thread, started by the daemon
(`hangard/src/phone.rs`), so a request from the phone never waits for anything else and the
thread answering it never touches a session directly. The two share exactly two things, each
behind a `Mutex`:

- a snapshot of the sessions, which the daemon writes under its lock;
- a queue of messages the phone sent, which the daemon drains and types into a terminal.

The snapshot carries each session's working directory and Claude Code session id but not the
path of its transcript: resolving one can mean listing both profiles' project folders, and the
snapshot is rebuilt twice a second, so the server thread resolves it when a conversation is
actually asked for and reads the file itself.

A message to a sleeping session waits. The session is woken first and the message is held a
few seconds, because until the agent takes the terminal what is there is a bash prompt, and a
message typed into a bash prompt is run as a command. See [the phone client](phone.md).

## Agents drive the window through files

`hangar sessions`, `show`, `next`, `read`, `send` and `new` run in an agent's terminal, in a
process of their own, and reach Hangar the way `hangar shot` does: through files under
`~/.local/state/hangar/control/`. No socket, so nothing listens and nothing new can be reached
from outside the user's account.

- The daemon writes `sessions.json` (`control::write_snapshot`) with each session's place in
  `view::waiting_order`, which is what `hangar next` reads.
- A command writes `requests/<id>.json` (under a dot name first, then renamed) and polls for
  `replies/<id>.json`. The daemon's tick reads them (`hangard/src/files.rs`).
- A request that changes the screen (`show`, `new` without `--background`) is handed to the
  window, which queues it in `turn::Turns` (`hangar-next/src/app/cli.rs`): a FIFO that grants the
  screen to one agent at a time with a minimum hold and pushes everyone back when the user clicks or
  types.
- A session opened or woken by an agent is followed by a `control::Launching` until Claude Code
  in it is ready. It answers Claude Code's folder trust dialog (`context::trust_dialog`) with the
  down arrow and Enter, one key per redraw, when the launch may; it never answers the wrapper's
  `Account?` line (`context::is_account_prompt`); and it types the first prompt only after the
  input box (`context::input_box_ready`) or a hook report has held for `READY_SETTLE_MS`.
  While the dialog is on screen nothing is typed, whatever the hook reported: Enter there picks
  "No, exit". The dialog is recognised only as the bottom of the screen: a "No" option and one
  that starts with "Yes, I trust this folder" (so "... and its repository" counts too),
  numbered or wrapped, with nothing under them but the "Enter to confirm" hint. A dialog with something drawn
  under its hint is not understood, so the session counts as not ready
  (`context::dialog_drawn`) and nothing is typed. Text queued for
  a running session (`Launching::queued`) waits and never presses a key.
- Before Claude Code starts in a folder Hangar made, `Daemon::start` writes the folder's own
  `projects["<folder>"].hasTrustDialogAccepted: true` into the account's Claude Code config
  (`claude_trust::grant`), so the dialog does not appear; the answer from the screen below is
  the fallback when that write did not land. The follows run on their own 100 ms loop
  (`files::FOLLOW_TICK`), not on the daemon's 500 ms tick, and log how long each start took to
  be ready for text.
- The launch answers the dialog only in folders Hangar made itself
  (`control::made_by_hangar`, used by `Launching::in_folder`): a worktree right under
  `<workspaces_dir>/<repo name>` whose `.git` file points into that repository's
  `.git/worktrees`, or a free chat right under any account's chats folder. Paths are compared
  resolved, case-insensitively on Windows. Who started the session
  does not matter; in any other folder the dialog is the user's, and the follow neither types into
  it nor gives up while it is on screen, nor once its keys are spent in a folder Hangar made.
  The follow drops its prompt, with a log line, when the terminal ends or when Claude Code's
  "didn't start because this folder isn't trusted" stays up with no dialog under it for
  `REFUSED_SETTLE_MS`. A new worktree or chat started from the window, and a
  session in such a folder woken by a click, is followed for that alone. Text sent to a running
  session that shows the dialog waits in the same follow instead of reaching it.
- The account question is avoided rather than answered with an `accounts::Pin`.
  `Pin::Account` defines a `claude` function for that one command that runs the real binary
  with the account's `CLAUDE_CONFIG_DIR`, as the wrapper's `_cc_exec` does; `Pin::Folder`
  exports the wrapper's `CLAUDE_ACCOUNT_YES=1` and drops it before the fallback shell;
  `Pin::Ask` leaves the question to the user. When `control/accounts/<pane-id>` records the account
  a session was opened with, waking it pins that account, so a woken session never changes
  account.

The account filter runs on both sides. The command finds its caller with
`accounts::agent_caller`, walking its parent processes up to a `claude` process whose own
environment names the account, and puts that account in the request; the daemon checks it with
`control::allowed` before the request is queued or run. A refused one is answered like a missing
session. See [agent control](agent-control.md).

## Following code without a language server

`core/symbols.rs` reads each source file line by line and records what it declares, plus the
comment written against it. It is not a compiler: it answers "where is this name defined"
and "what does its comment say", which is most of what following code needs, and it does it
for six languages at once with nothing to install and no server to start. A name defined in
more than one place is not guessed at; the search pane is opened with that name instead.

## The session daemon

`hangard` runs every session whether a window is open or not. It reads `panes[]` from
`config.json` and keeps them asleep, and waking one calls `hangar_core::pane::launch`.

Threads, with no async runtime:

- **One reader per running terminal** (`hangard/src/live.rs`). It waits on the PTY with `polling`,
  parses what the program wrote into an `alacritty_terminal::Term`, and passes the same bytes to
  every client watching, all while holding the grid's lock. Keys waiting for the program are
  written before any output is read, and a long run of output stops being read as soon as a
  key arrives, so a key never waits behind output or behind the grid's lock. Attaching takes that lock too, renders
  the grid as escape sequences (`render.rs`) and subscribes, so a client gets each byte once.
- **Three per client** (`server.rs`): one reads its frames, one writes what a channel hands it,
  and one notes the keys it typed (`typing.rs`). The reading thread writes a key to its
  terminal before anything else, from the terminals that connection already typed into, so a
  key never waits for the state lock below; who typed, the terminal's size and the turn being
  typed are noted afterwards, in order, on the third thread.
- **The tick** (`files.rs`), every 500 ms: the files hooks and commands write (renames, Claude
  session ids, close and control requests, `sessions.json`), with `Show`, `Open`, `Filter`,
  `Lid` and `hangar shot` handed to a client that said it is a window.
- **The git scan**, every 4 s, for each session's project and branch.
- **The speed thread** (`speed.rs`, Windows only): takes every process of the agents and dev
  servers off power throttling, which would keep them on the slow cores.
- **The saves thread** (`saves.rs`): writes `events.json`, `links.json` and `sessions.json`
  from bytes handed to it under the state lock, newest bytes per file, so a disk that takes
  seconds to flush never holds the lock or the tick. A stop waits for it before the process
  ends. `config.json` is still written in place, because a request's answer promises it.

State lives in one `Mutex` (`daemon.rs`). Nothing takes a grid lock while holding it, and the
terminal threads never take it: their title, bell and exit notices go through a channel to a
thread of their own. That keeps the two locks from ever being waited on in opposite orders.

Every client request and the tick wait for that state lock, so work under it must stay in
memory. `Daemon::lock` returns a guard (`held.rs`) that logs any wait for the lock, or any hold
of it, past 500 ms, with the file and line that took it. The tick times each step, and the
parts of `publish` as `publish/<part>`: a tick over 1 s is logged at once with its slow steps
(`hangard: one tick took ...`), and once a minute a line lists the steps whose average passed
15 ms or that once took 1 s, with their peak.

### Turns read aloud

Each survey also follows every session's turns (`hangar_core::speech::turn`): what the user
typed reaches `Daemon::input`, a turn ends when the state leaves working, and its text, Claude's
last reply or the quiet screen of another agent, goes out as `SessionDetail.turn`. The window
decides what to say (`speech::rules`) and runs `speech::pipeline` on a thread of its own per
utterance, so a network call or a playing sound never holds `update`; a new utterance, a new
prompt or another session sets that utterance's `Stop`, which kills its programs and silences
it. Utterances of one session queue behind each other on that thread.

A spoken conversation adds a listening thread (`crate::speech::hear`, started by
`App::converse_tick`), which reads the microphone until a silence, transcribes it and returns
`Message::Heard` with its number; a listening that was replaced comes back stale and is
dropped. The agent's messages are said as the chat's transcript reader delivers them
(`App::converse_arrived`). See [voice.md](voice.md).

### The window as a client

`hangar-client` (`crates/hangar-client`) is what a window uses to talk to `hangard`. One thread
reads the socket and one writes a queue, so the window never waits on the daemon. Each attached
session is a `hangar_core::terminal::session::Session` fed with the daemon's bytes on the reading
thread, the grid the window draws; its input and size go back through `Session::link`.
Everything else arrives as `Event`s on a channel, which `daemon_stream` turns into messages.
A grid's output wakes the window only while a recent view drew it (`screen::Drawn`): the
terminal kept attached behind the chat changes nothing on screen, so its output is handed over
by the daemon thread at most every `HIDDEN_EVERY` (250 ms) instead of every frame.

A message sent from chat mode is typed into Claude Code's prompt, and Enter goes only once the
window reads the message in the input box on its own copy of the screen. Three rules keep that
reading true. A session stays attached while a message to it is on its way, even after he opens
another session in its pane, and is let go once the prompt took the message. The text kept for
the previews (`Screen::last_lines`) is dropped while the view is scrolled up, so the prompt is
read from the live grid, never from rows saved before the scroll. It is skipped too while the grid holds output
the window has not taken yet. And the window's clock
(`chat_overdue` on `Message::Tick`) settles any message older than its own waits allow, so a
bubble never stays "esperando a Claude Code…" or "enviando…" for good.

The moment Enter submits a message, the window shows its session as *trabajando*
(`Local::prompted`), since the daemon only hears it from Claude Code's `UserPromptSubmit` hook
seconds later. The daemon's word takes over as soon as it reports the session working or
asking, and the window's alone lasts at most `cards::PROMPTED_MS`.

The daemon is the only writer of `config.json`. A window sends its changes as `SaveConfig`,
carrying its copy and the copy it started from, and the daemon takes only the top-level fields
the window changed (`config::merge_settings`), never `panes`.

### A native webview inside the GPU window

On Windows the artifact viewer of `hangar-next` shows an HTML page (a copy, or the claude.ai
page) in a WebView2 child window of its own window (`crates/hangar-next/src/artifacts/web.rs`).
The webview is not `Send`, so it lives in the window's state and is touched only on the main
thread, where iced runs `update`, `view` and `draw`. `update` asks iced for the window's handle
with `iced::window::run` and builds the webview with `hangar_view::builder`, the settings and page
server the `hangar-view` window uses, so both open a profile folder the same way.

iced knows nothing about the webview, so two things keep them in step. Each `view` marks whether
it drew the page's place in the viewer's body and whether any layer is stacked over the window;
the webview shows only when the place was drawn and nothing covers it. The place is a canvas
that reports its rectangle from `draw`, and the webview moves only when the rounded rectangle
changed. A click iced receives is outside the page, so it hands the keyboard back to the window.

