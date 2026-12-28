# The session daemon and its clients

Hangar was once one process: the GTK window opened every terminal, so closing the window or a
hang in its drawing took every agent down with it (`docs/decisions.md`, "One process, no
daemon"). A daemon, `hangard`, now owns every terminal and session, and windows are clients that
attach to it, show it and send it input. A client can crash, close or be replaced without
stopping a single agent. The GTK window was removed once `hangar-next` replaced it.

## Pieces

```text
            hangar CLI and hooks (unchanged: files under ~/.local/state/hangar)
                                   │
                                   ▼
 ┌────────────── hangard (no window) ───────────────┐
 │ sessions from config.json · PTYs (ConPTY / Unix) │
 │ alacritty Term per session · state, links, phone │
 └───────────────▲───────────────────────▲──────────┘
     local socket│ (hangar-proto)        │
        ┌────────┴───────┐      ┌────────┴────────┐
        │ hangar-next    │      │ hangar-next     │
        │ (a window)     │      │ (another one)   │
        └────────────────┘      └─────────────────┘
```

| Crate              | Path                  | What it holds                                             |
| ------------------ | --------------------- | --------------------------------------------------------- |
| `hangar-core`      | `crates/hangar-core`  | The modules with no window: config, status, control, chat, git, accounts, phone, platform, terminal session and keys |
| `hangar-proto`     | `crates/hangar-proto` | Messages between daemon and clients, and their framing    |
| `hangard`          | `crates/hangard`      | The daemon binary                                         |
| `hangar-client`    | `crates/hangar-client` | What a window uses to connect, list, attach and type     |
| `hangar-cli`       | `crates/hangar-cli`   | The `hangar` command                                      |
| `hangar-next`      | `crates/hangar-next`  | The GPU-rendered window                                   |

## What the daemon owns

- **Sessions.** It reads `panes[]` from `~/.config/hangar/config.json` at start, exactly as
  `restore_panes` does now, and writes the file back with the same format (atomic `.json.tmp`
  rename). A saved session starts asleep and wakes with
  `claude --resume <id> || claude --continue || claude`, as today. A new Claude Code session
  gets its conversation id from the daemon before it starts: a UUID v4 stored at once in
  `claude_session` and passed as `claude --session-id <uuid> || claude`, so a client follows
  the transcript from its first line instead of waiting for the session-id hook at the first
  prompt. The hook still reports the id on every prompt, which is how a pane follows `/clear`.
  A session with an id wakes with `claude --resume <id> || claude --session-id <id> || claude`:
  an id that never got a prompt has no transcript to resume, so it starts under the same id
  again rather than with `--continue`, which would take another pane's conversation in the
  same folder.
- **Terminals.** One PTY (ConPTY on Windows, a Unix PTY on Linux, through
  `alacritty_terminal::tty`) and one parsed grid per awake session, in `hangard/src/live.rs`. The
  daemon reads the PTY with its own loop rather than `alacritty_terminal`'s `EventLoop`, because
  clients need the raw bytes (see `docs/decisions.md`); the grid, sizes and text reading are the
  same `terminal/session.rs` pieces the window uses. Windows and Linux run the same terminal
  code. A session starts through `hangar_core::pane::launch`,
  the same function the window calls.
- **The file protocol.** Everything under `~/.local/state/hangar/` that the window reads on its
  tick moves to the daemon: `status/`, `claude-session/`, `rename/`, `close/`,
  `control/requests` and `replies`, and `control/sessions.json`. The `hangar` CLI and the Claude
  Code hooks keep working with no change. Requests that change what is on screen (`Show`, which
  `hangar show` and `hangar next` send, `Open` and `Filter`) and `hangar shot` are
  forwarded to a client that said it is a window. With several windows open (the work
  one is a second window), it is the one the user used last: a window sends `Showing` when he
  opens a session in it or brings it to the front, and the newest window wins before any did.
  With none attached the daemon answers that no window is open, and a shot request waits for one. Saving a view only edits `config.json`, so
  the daemon does it itself. The daemon marks its `sessions.json` with `"writer": "hangard"`.
- **The lid ("☕").** The daemon holds the `handle-lid-switch` inhibitor (`systemd-inhibit` on
  Linux, a no-sleep request on Windows) for `hangar lid` and for `ClientMessage::Lid`, and says
  whether it holds it in the session list's `lid`. It starts off, and `hangard stop` lets go.
- **Agent commands.** `hangar status-of`, `pr`, `events`, `media`, `tasks`, `review`, `def`,
  `mark <id> <estado>`, `snooze`, `wake`, `remove-worktree`, `outside`, `view --delete` and
  `quiet` are control requests the daemon answers itself (`crates/hangard/src/agent.rs`),
  after the same account check as the others; `Detail` and `Events` leave out what belongs to
  another account. See `docs/agent-commands.md`.
- **The phone server** on `127.0.0.1:4477` (`phone` in `config.json`), since it reads session
  state and sends keys. The server and page live in
  `hangar_core::phone` (`docs/phone.md`); `hangard/src/phone.rs` feeds it. On every tick the
  daemon publishes the phone's copy of the sessions (state, project, branch, pull request and
  links, the last 24 terminal lines when there is no conversation yet or the session asks for
  the user, the account question), the saved views, the worktrees of every configured repository,
  the free chats, the notices and the terminal the phone is reading, then carries out what the
  phone asked: typing (a sleeping session is woken and the message waits for its agent, as in
  the window), keys, unread marks, pause, rename, close, new sessions on a worktree, a new
  branch or a free chat. The daemon owns the token: it writes one into `config.json` on start
  when there is none, a window's save never changes `phone`, and `hangar phone` asks the
  running daemon for it (`phone` message) instead of writing the file. The notices are the
  daemon's: each logged "asked" or "finished" event, the last fifty, read and cleared from the
  phone; they start empty when the daemon starts.
- **What a card shows beside the state.** Each session's list entry carries a detail
  (`SessionDetail` in `hangar-proto`): the `📍 Estado` and `⏭️ Te necesito para` lines of the
  agent's last reply (`hangar_core::chat::last_estado` and `last_need`, the transcript read at
  most every 5 seconds and only when it changed), its pull request with checks and review
  decision, its context, cost and rate limits, and its Portless servers.
- **Pull requests.** A thread runs `gh pr view --json number,state,isDraft,url,title,
  statusCheckRollup,reviewDecision` in every worktree with a session except the main ones,
  every 90 seconds and at once for a new worktree, asking the `gh` account that answered last
  (`hangar_core::pr::scan_status`, the same account order the window uses). `HANGAR_GH` names
  another `gh` program, which is how the tests use a fake one.
- **Context and cost.** The user's Claude Code `statusLine` saves what Claude Code hands it to
  `<state>/statusline/<Claude session id>.json`; the daemon reads it when it changes. Without
  that file the context used comes from `message.usage` of the transcript's last reply, with no
  cost or limits (`hangar_core::usage`).
- **Local servers.** Every 10 seconds it reads Portless's routes (`~/.portless/routes.json`,
  `~/.portless/proxy.port`) and Portless Studio's route to folder map
  (`<config dir>/portless-studio/route-projects.json`), matches them to sessions by worktree and
  checks that each server accepts a connection. It never writes those files.
- **The event log.** State changes worth telling (a session starts asking, or finishes while it
  was working, `hangar_core::notify::worth_telling`), pull request changes and Estado changes are
  logged with their time in `<state>/events.json`, the last 500 kept, and pushed to every client
  as they happen. This replaces the window's notification list for daemon clients.
- **Putting off and "No molestar".** `snoozes` (by session id: until when, and the state it had)
  and `quiet` (until when, or until turned off) live in `config.json`, written only by the
  daemon: a window's `SaveConfig` never changes them. A snoozed session leaves the waiting queue
  until it is due or its state changes. While quiet is on, logged events carry `notify: false`
  and `held: true`, so no client raises a toast or notification for them.
- **Files, review and code** (`hangard/src/code.rs`, requests in `hangar_proto::code`). For each
  session folder a client asks about, the daemon keeps a `hangar_files::FileIndex` (every file
  git keeps, for quick open), the explorer's `Tree` and a file watcher; they start with the
  folder's first request and stop once no session works there. Watcher batches refresh the index
  and the tree, wake clients waiting in a `watch` request, and reach the folder's language
  servers as `workspace/didChangeWatchedFiles`. The commit each session started from is recorded
  the first time the daemon starts it, in `<state>/review/starts.json`; a session it never
  started reviews from its branch's merge-base until then. Viewed marks live in
  `<state>/review/<session>/<base>.json` and are removed with the session. Language servers
  (`hangar_lsp::Servers`, found on `PATH`) run one per folder and kind, started by the first
  request for the language, stopped after 15 minutes without requests or with the folder's last
  session. A rename only returns the edits: the client applies them, since only it knows which
  files have unsaved changes.
- **Links, titles and artifact copies** (`hangard/src/titles.rs`). A thread reads every two
  seconds what each changed Claude transcript added (`session_links::read_from`), adds the
  pull requests, tickets and artifacts it finds to the session's `links.found`, and keeps their
  titles (an Artifact tool result's title, or the text of a Markdown link in an assistant
  message) in `<state>/links.json`, apart from `config.json`. A window that saves an older
  record with `Update { links }` therefore cannot erase a title. URLs of claude.ai templates (a
  `quickstart` result, a `type_url`) are not kept. Each artifact's file is copied once per
  version into `<state>/artifacts/<id>/<version>/`, up to 16 MB, so it still opens after its
  scratchpad is cleaned; a multi-file artifact gets every listed file at its served path, and
  a page published whole (`publish_version`) is written from the call's input. A publish call of
  the claude-artifacts server waits in `links.json` (`pending`) until its result is read, maybe
  on a later pass. Clients get the titles in `SessionDetail.links`, completed with what other
  sessions know of the same artifact (`Store::shared`); `CodeRequest::Artifact` returns an
  artifact's text, only for an artifact of that session.
- **What each link is about** (`hangar_core::link_details`, same thread). Every pull request
  and issue a session links is asked of `gh … view --json` for its title, state and checks,
  at most four new questions a pass; an open or draft one is asked again after ten minutes, a
  merged or closed one never. Each Markdown or HTML document the session wrote or linked is
  read (its first 256 KB) for its own heading and first paragraph, at most 16 a pass, and again
  whenever the transcript shows it written. A ticket takes its title and status from a Jira or
  Linear tool result already in the transcript; nothing asks Jira. An artifact keeps the time
  of its first and newest publish. Raising `artifacts::SCAN` (now 4) makes the next start of
  hangard read every transcript again from the start, so restarting it fills these in for
  sessions read before.

## What a client does

A client draws sessions and sends input. It keeps no session alive and holds no state that would
be lost if it closed: the active session, filters and saved views stay in `config.json`, written
by the daemon on the client's request.

### Who writes config.json

While `hangard` runs it is the only process that writes its `config.json`. A window keeps its own
copy for its settings and, in daemon mode, every `Config::save` it makes (filters, views, icons,
expanded groups, font, ticket links, the phone and voice records) becomes a `SaveConfig` request
carrying two copies: the window's current one and the one it started from, which is what it
loaded at start or what the daemon last accepted from it. The daemon compares the two field by
field (the top-level keys of `config.json`) and takes only the fields the window changed, keeping
its own value for the rest; `panes` is always the daemon's. So a view one window saves survives
a rename the daemon saves later, and a second window whose copy predates that view can change a
filter without removing the view. Two windows changing the same field: the later save wins.

A save made while the daemon is away is kept and goes with the next save or the reconnection.
The window does not take other clients' settings into its own copy while it runs; it sees them
the next time it starts.

### What a window restores

Each list the daemon sends carries, beside the sessions, every session's saved record (the
`panes[]` entry): its Claude Code conversation id, its unread mark, whether it was left on its
conversation, and its links. The window takes the conversation id as it is, and the mark, the
flag and the links when the daemon's value changed; it sends its own changes with `Update`. The
conversation id comes from Claude Code's hook (`claude-session/`), and a wake always resumes the
latest one reported, also when it was reported after the session was restored or opened.

## The window as a client

`hangar-client` (`crates/hangar-client`) is the library every window uses. It connects to the endpoint of the roots in use (`hangar_client::endpoint`,
which follows `HANGAR_PROFILE`), says hello, and reconnects with a delay that grows from 100 ms
to 2 s when the daemon goes away, attaching again to every session it was showing. Each attached
session is a `Screen`: an `alacritty_terminal` grid fed with the daemon's bytes, with its title,
bell, exit, last change and text. Requests answer with an id; answers, session lists and the
window's CLI requests arrive as `Event`s on a channel the window drains.

In the window:

- the panes are the daemon's sessions;
- new, wake and close go to the daemon, and so do renames and pauses;
- the CLI's `show`, `next`, `open` and `filter` requests and `hangar shot` reach the
  window through the daemon and are answered through it;
- closing the window ends no session.

Run it on the same profile as the daemon: `hangar-next --profile <dir>` (or `HANGAR_PROFILE`),
with `<dir>` written exactly as it was given to `hangard --profile` once made absolute, since a
profile's pipe name is a hash of it. The `hangar` CLI always reads `HANGAR_PROFILE`, since the
hooks inside a profile's sessions must report to that profile, and a profile's daemon puts it in
every session it starts, so a window opened from inside one is a client of that same daemon.

When the daemon's terminal for a session changes size (another client typed into it, or the
attach found it at another size) the window hears `Resized` and gives its own grid that size
without sending it back as its own, so the bytes that follow draw on the grid they were written
for. The window resizes its own grid as soon as its pane changes and the daemon hears the size
100 ms later, so a size the terminal does not take (another client typed last, or the pane
shrank and grew back to the size the terminal already has) is answered with `Redraw` and a
fresh snapshot; without it that grid kept a shape the program never drew for and the pane
showed black. `Redraw` resets the screen as `Attached` does, and `Bye` ends the connection, after which
the client reconnects as it does when the daemon goes away. The reset empties the window's
scrollback, and the snapshot that follows writes it again from the oldest line down. When the
user had scrolled up, the window keeps the same line at the top of the pane, found by its
position from the oldest line, while the snapshot arrives and for 2 seconds after it, unless
the user scrolls in that time. The text being read stays where it is.

## Protocol

A local socket: a Unix domain socket at `~/.local/state/hangar/hangard.sock` on Linux and macOS
(in a private `/tmp/hangar-<uid>` folder when that path is too long for a socket), a named
pipe `\\.\pipe\hangard-<user>` on Windows (a profile's daemon adds a hash of its state folder to the pipe name). Each message
is a 4-byte little-endian length followed by the message, whose first byte says whether JSON,
terminal output or typed input follows. Control messages are JSON (`serde_json`), so a new client in any language can speak
them; terminal output travels as raw bytes in a binary frame, so the hot path does no encoding.

Terminal output reaches a client as the same bytes the program wrote. A client runs its own
`alacritty_terminal::Term` and feeds it those bytes, so drawing never waits on the daemon. When a
client attaches to a session, the daemon first sends the visible screen and scrollback rendered as
escape sequences from its own grid, then the live bytes, so the client's grid matches without
replaying history.

The full message list is in `crates/hangar-proto/src/lib.rs`, documented there for anyone writing
another client. Beside sessions, attach and input, it has `snooze`, `set-quiet`, `events` (the
log after a time) and `ping`, which the daemon answers with `pong` at once: a client pings every
second (`hangar-client` does, and reports `latency` and `since_pong`) so it notices a daemon that
stopped answering before the socket fails.

What the card menus and the new-session dialogs of a window need is there too: `mark` sets a
session's state by hand ("Marcar como": trabajando, te necesita, listo, en pausa), `remove-worktree`
closes the sessions of a worktree and removes it with the same checks as
`hangar close --worktree` (`force` discards pending work), and `new` opens a session in a folder,
in a new worktree of a configured repository (`repo` and `branch`, "Nuevo worktree") or in a new
free chat (`chat`, "Nuevo chat libre"). A client that is done but whose process goes on sends
`goodbye`, and the daemon closes the connection, so its threads end.

`code` carries one request about files, a review or code: `query` (quick open), `rows` (the
explorer's visible rows for a set of open folders), `read`, `watch` (waits until the folder
changes on disk), `review`, `review-file` and `set-viewed` (the "Revisión" view, against the
session's start, uncommitted changes, the branch or one commit), and `definition`,
`implementation`, `references`, `hover`, `symbols` and `rename` for the language servers, with
columns in UTF-8 bytes whatever the server counts in. Each runs on a thread of its own and is
answered with a `code` message carrying the answer, or a failed `done`. A file with no server
installed gets an `unavailable` answer naming the program and the command that installs it.
`hangar-client` returns each answer on a channel of its own (`Client::code`), not as an event.

## One daemon per state folder, and stopping it

A starting daemon first tries the socket and exits if another daemon answers there. Then it
takes an exclusive lock on `<state>/hangard.lock`, held until it exits, before it binds the
socket and before it reads or writes `config.json`. Of two daemons started at once on one
folder, the one that does not get the lock exits having written nothing but the empty lock
file.

`hangard stop` (with `--profile <dir>` for a profile's daemon) asks the running daemon to stop.
The daemon is what keeps every program alive, so it refuses while any session is awake and names
them. `hangard stop --force` stops anyway: the daemon saves `config.json`, ends every running
program (each session comes back asleep on the next start, its conversation resumable), answers,
sends every client `Bye` and exits. Sleeping sessions lose nothing either way.

## A client that falls behind

The daemon never waits for a client. What waits for one client is bounded at 8 MiB of frames.
When a session's output for a client would pass that, the daemon drops what it still held of
that session for the client and stops queuing its output; once the client has read the rest, it
gets `Redraw` for the session and a fresh snapshot of the screen, then live output again.
Messages are never dropped: a client whose unread messages alone pass 16 MiB gets `Bye` and is
disconnected.

## Running beside the current Hangar

The daemon and the current window must never serve the same state directory at once: both would
answer control requests and both would write `config.json`. Until the user switches:

- `hangard --profile <dir>` uses `<dir>/config` and `<dir>/state` instead of the real roots, and
  `hangard import --profile <dir>` copies the current `config.json` there, so the new stack is
  tried with the real sessions list while the installed Hangar keeps running.
- The daemon refuses to start on the real roots while `control/sessions.json` shows a live
  window (written less than `STALE_MS` ago, without the daemon's `writer` mark), and on any
  roots while another daemon answers on the socket.
- The other way round, a window built from this branch without `HANGAR_BACKEND=daemon`
  refuses to open while `hangard` answers on the endpoint of its state folder, and says in a
  dialog to open the daemon-mode window or run `hangard stop`. With no daemon it opens as
  before. The installed build predates the check, so closing it before starting `hangard`
  stays the user's job.
- A session started by a profile's daemon gets `HANGAR_PROFILE=<dir>` and
  `HANGAR_BACKEND=daemon` in its environment, so the `hangar` command its hooks run reports to
  the profile. That only holds when the `hangar` found
  on `PATH` is a build that knows the variable; the installed one sends reports to the real
  state folder, where the window ignores ids it does not have.

Switching is: close the installed Hangar, start `hangard`, start a client. Going back is: stop
`hangard`, start the installed Hangar. Both read the same `config.json`.

## Choices

- **Rust for the daemon**, reusing `terminal/session.rs` and the modules with no window. A terminal
  daemon spends its time moving bytes between PTYs and sockets; Rust does that with no garbage
  collector pauses, and the code already exists.
- **Threads, not an async runtime.** One reader thread per PTY already exists inside
  `alacritty_terminal`; the daemon adds one thread per attached client. Hangar has a handful of
  clients and some tens of sessions, which threads handle without the weight of `tokio`.
- **`interprocess`** for the local socket, because the standard library has Unix sockets but no
  named pipes on Windows.
- **The new client draws with the GPU through `wgpu`** and reuses `alacritty_terminal` for the
  grid, so its terminal and the daemon parse the same way. Its toolkit and design are decided in
  `docs/decisions.md` when that client starts.

## Known gaps

- The state held while the user types is a window feature the daemon does not compute.
  `sessions.json`'s `active` is the session the window used last reported with
  `ClientMessage::Showing`.
- Estado lines come from transcripts under the `projects` folder of each account (`~/.claude`,
  `~/.claude-work`) only; a status line copy exists only while the user's `statusLine` tee is installed.
- The daemon sends `DaemonMessage::ConfigChanged` to every other client when one saves
  settings, which applies them at once. Two windows changing
  the same top-level field: the later save wins.
- The phone's notices start empty when the daemon starts; the event log itself survives.
