# What agents can do through `hangar`, and what they cannot yet

Agents running in Hangar sessions drive it with the `hangar` command. This document lists what the
window can do that an agent cannot, and the command each gap gets. It is the plan for tasks T22
and T24 in `odd/tasks/session-daemon.md`.

## How a command reaches the daemon

The `hangar` CLI never uses the daemon socket. It writes a request file in
`control/requests/` and waits for the reply (`crates/hangar-core/src/control/cli.rs:95-123`). The
daemon reads that folder, checks the caller's Claude account (`crates/hangard/src/files.rs:283-322`),
and runs the `Action` itself, or forwards `Show`, `Open`, `Filter` and `Lid` to a window
(`files.rs:326-330`). The socket's `Hello` carries no account, so every new agent command is a new
`Action` variant that calls the daemon's existing function. A command that went straight to the
socket would let an agent act on another account's sessions.

## Gaps, by payoff

| Gap | Command | Daemon support today |
| --- | --- | --- |
| Own project logo from an image | `hangar icon <proyecto> --image <archivo>` | none; design below |
| Another session's Estado, need, PR, context and servers | `hangar sessions --detail`, `hangar status-of <id>` | `SessionDetail` exists but `sessions.json` lacks it |
| Wait for events instead of polling | `hangar events [--since 10m] [--follow]` | `Events` |
| A session's PR and failing checks | `hangar pr <id>` | `SessionDetail.pr` |
| Send a file or image to another session | `hangar send <id> --file <ruta> [texto]` | none |
| Set a state by hand | `hangar mark <id> working\|needs-you\|done` | `Mark { state }` |
| Snooze a session | `hangar snooze <id> <30m\|2h\|hh:mm\|off>` | `Snooze` |
| Delete another session's worktree | `hangar remove-worktree <id> [--force]` | `RemoveWorktree` |
| Photograph one view | `hangar shot [png] --view diff\|branch\|chat\|files --session <id>` | `Shot` has no view |
| Link something to another session | `hangar link --session <id> <url>...` | `Action::Link` takes a session already |
| List a conversation's media | `hangar media <id>` | none; `hangar-chat` parses it |
| List subagents and background commands | `hangar tasks <id>` | none; `hangar-chat` lists them |
| Start a review of a session | `hangar review <id>` | none |
| Wake a sleeping session | `hangar wake <id>` | `Wake` |
| Manage saved views | `hangar views`, `hangar view <nombre> --delete` | `SaveView` only |
| Session path, open it outside | `hangar path <id>`, `hangar outside <id> code\|files\|terminal` | none |
| Ask for a definition | `hangar def <id> <símbolo>` | the daemon's language servers (T12a) |
| Do not disturb | `hangar quiet on [--until hh:mm] \| off` | `SetQuiet`; kept out of the agents' usage text, like `phone`, since it mutes the user's alerts |

## What was built

Every gap above has its command now (tasks T22 and T24). Each one is a control request, so the
account check applies, answered by the daemon in `crates/hangard/src/agent.rs`; the in-process
window answers the ones it can (`mark` with a state, `wake`, `view --delete`, `outside`, and
`shot --view`) and says that the rest need `hangard`. Differences from the table:

- `hangar def` takes a place, not a symbol: `hangar def <id> <archivo:línea:columna>`, counted
  from 1. The daemon's language servers answer "where is the name under this cursor", which is
  what the editor asks; a workspace symbol search is not among their requests.
- `hangar path` reads the session list itself; nothing else is needed for a folder the caller
  already may see.
- `hangar send --file` copies the file where the window's "Adjuntar" puts attachments and sends
  the same sentence, through the existing `Send` request.
- `hangar events --follow` waits in the daemon (up to `--wait` seconds) for the next event
  instead of polling.
- `hangar mark <id> paused` is refused: pausing is `hangar pause`.
- `hangar link --session` and `hangar shot --view` reuse `Link` and `Open`; `Open` gained the
  `chat` and `files` targets.

hangar-next carries out `hangar open` at the file and line, `hangar diff` and `--branch` in its
Revisión view, and `shot --view chat|files|diff|branch` on that view
(`crates/hangar-next/src/app/cli.rs`). Requests that change the screen wait their turn there, and the user's clicks push agents back. `hangar new` without `--background`
has hangard ask the window to show the new session.

## Own project logo

Today a committed logo file or the cached GitHub avatar wins over `config.icons`, so
`hangar icon <proyecto> 🚀` changes nothing visible on a project that has either.

1. The image lives in the config folder, which survives a cache cleanup:
   `<config>/logos/<repo-name>-<short hash of the path>.png`.
2. `config.json` gains `logos`, a map from repo path to that file, empty by default and skipped
   when empty.
3. `Action::Icon` gains an optional `image`; the CLI canonicalizes the path, and the daemon checks
   the caller may use the repo.
4. The daemon refuses files over 1 MB or not PNG, JPEG, WebP or SVG, re-encodes to a square RGBA
   PNG of at most 128 px (SVG rasterized), writes it atomically and saves `logos`.
5. Both clients draw a configured logo first, then a committed one, then the avatar, then text,
   and redraw when `logos` changes. A hand-set emoji then also wins over a discovered logo.
6. `hangar icon <proyecto> --image <archivo>` sets it; `hangar icon <proyecto>` clears both.
   Messages: "logo de <proyecto> cambiado", "esa imagen no sirve: solo PNG, JPEG, WebP o SVG de
   hasta 1 MB". The window gets "Elegir imagen…" in the project icon prompt.

## Presentations: `hangar present`

An agent answers "muéstrame" with a presentation that covers the whole window, instead of
leaving pictures and links for the user to open one by one:

```sh
hangar present evidence/                      # every picture, video, PDF, page and note in it
hangar present before.png after.png demo.mp4 --title "FS-810 · Evidencia"
hangar present deck.json                      # titles and notes per slide
hangar present step-4.png --add               # adds a slide to the one on screen and shows it
hangar present --at 3                         # moves the one on screen to slide 3
```

The command line builds the deck (`crates/hangar-core/src/present.rs`): one slide per file by
its extension, a folder's files by name, web addresses as links, Markdown and text files read
into the request. A deck file is JSON with a `title` and `slides`; each slide takes an optional
`title`, an optional `note` (Markdown shown under it) and exactly one of `image`, `images` (side
by side), `video`, `pdf`, `html`, `url`, `markdown`, `file` (by extension), `hangar` (a
component object, as in a ```hangar fence), `code` (a source file, with `lines` such as
`40-80` for part of it) or `diff` (the arguments of a `git diff` run in the deck's folder, empty
for what is not committed). Paths in a deck file are read from its own folder. An `html` slide
is the free form: an agent that wants a diagram, an animation or an interactive explainer
writes its own page, and it runs inside the window with its scripts.
A missing file, an unknown kind or a slide with two contents fails the command with the reason,
so the agent fixes it before the user sees anything.

The deck travels in `Action::Present`, which hangard forwards to the window like `Show`, and it
waits its screen turn. The window draws it as a layer over everything but Ctrl+K and the dialogs
(`crates/hangar-next/src/app/present.rs`): the deck's title and the presenting session, the
slide's title, the slide, its note, and a strip of every slide. ← → Space and the
strip move through it; Esc closes it. "Chat al lado" (or C) draws the presenting
session's chat to the right of the slides, so the user can write to the agent while it
stays on screen, and "Comentar" opens it with "Diapositiva N «title»: " in its box. While the
chat is beside the slides, its pane draws nothing, so only one box takes the keys; letters
and Space go to that box, Page Up and Page Down change the slide, and Esc hides the chat. Pictures are read on a worker thread for the slide on
screen and the next one. A video, a PDF, an HTML file or a claude.ai page shows in the same
WebView2 popup the artifact viewer uses, served by `hangar-view`'s local server, which answers
the range requests a video needs to seek. Elsewhere, and for any other web address, "Abrir
aparte" opens it in its own program or the browser.
