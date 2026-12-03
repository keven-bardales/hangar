# The phone client

Hangar serves a small web app of its own, so the sessions on this machine can be read and
answered from a phone: the list with each agent's state, each session as a conversation, and a
box to write back. It is a page, not an app store app, so it installs from the browser and is
restyled by editing one file.

Nothing about it is public. The server binds `127.0.0.1` and only Tailscale carries it to the
phone, which means there is no port open on any network, and the conversations never leave this
machine.

## What it is made of

| Piece                      | What it does                                                         |
| -------------------------- | -------------------------------------------------------------------- |
| `crates/hangar-core/src/phone.rs` | The HTTP server and every route, as a function from request to reply |
| `crates/hangard/src/phone.rs` | What the daemon publishes to it and how it carries out the phone's actions |
| `assets/phone/index.html`  | The whole page: markup, styles and script in one file                |
| `assets/phone/sw.js`       | The service worker, which is what makes it installable               |
| `assets/phone/manifest.webmanifest` | Its name, colours and icon on the home screen               |
| `crates/hangar-core/src/pairing.rs` | Pairing codes, device tokens and the QR                     |
| `crates/hangar-core/src/tailscale.rs` | What Tailscale says about this machine, and `tailscale serve` |
| `hangar phone`             | Turns it on, pairs a phone, lists and disconnects phones             |
| "Conectar teléfono"        | The window's screen for the same, from the command palette           |

The assets are compiled into the binary with `include_str!`, so there is nothing to deploy and
no second process: rebuilding Hangar ships the new page. When a `phone-web/` folder sits beside
the program, the server serves that instead (see "Serving the phone app" below).

## Who runs it

The process that owns the sessions runs the server. The installed window does, when it runs its
own sessions. When the window is a client of `hangard`, the session daemon (`docs/daemon.md`),
the daemon runs the same server and page instead, fed from its own sessions, and the window runs
none. Everything below holds for both. With the daemon, the token is the daemon's: it writes one
into `config.json` on start when there is none, and `hangar phone` asks the running daemon for
it rather than writing the file itself, so the daemon's next save cannot lose it. The notices
are the daemon's event log of sessions asking for him or finishing, kept since the daemon started.

## Setting it up

Connecting a phone takes three steps, and the window walks through them on one screen:
`Ctrl+K`, "Conectar teléfono".

1. **Turn the server on.** The switch on that screen, or `hangar phone on`. It starts at once,
   with no restart of `hangard`, and stays on across restarts because it is saved in
   `config.json` as `phone.enabled`. A new config has it off.
2. **Publish it in Tailscale.** The screen says what is missing: Tailscale not installed, not
   logged in, or Hangar's port not published. When only the last is missing, "Publicar en
   Tailscale" (or `hangar phone serve`) runs `tailscale serve --bg 4477` for you. Installing
   Tailscale and logging in are the owner's steps, since they need an account and, on Linux,
   `sudo`; the phone needs the Tailscale app logged in with the same account.
3. **Scan the QR.** The screen shows a QR, the same code as text, and how long it has left. The
   phone's camera opens `https://<machine>.<tailnet>.ts.net/#pair=<code>`, the app sends the
   code back, and the screen switches to "Listo: <phone> quedó conectado." From the terminal,
   `hangar phone pair` prints the same QR with half blocks and waits until it is used.

`tailscale serve` is what turns `http://127.0.0.1:4477` into
`https://<machine>.<tailnet>.ts.net` with a real certificate, which the page needs: a service
worker, and therefore installing to the home screen, only works over HTTPS or on localhost. It
needs MagicDNS and HTTPS certificates enabled in the tailnet, both of which are on by default.
`tailscale serve off` takes it down again. Until the port is published, the QR points at
`http://127.0.0.1:4477`, which only opens on this machine, and the screen says so.

Away from home nothing changes: Tailscale is a private network, not a local one, so the phone
reaches the laptop over mobile data the same way. The laptop has to be awake, because that is
where the agents and the conversations are.

### The `hangar phone` commands

| Command                    | What it does                                                    |
| -------------------------- | --------------------------------------------------------------- |
| `hangar phone`             | The state, the master token and the old link with `?t=`         |
| `hangar phone on` / `off`  | Starts or stops the server now; without `hangard` running, only the config changes |
| `hangar phone pair`        | A QR, the link and the code; waits until a phone uses it or it expires |
| `hangar phone devices`     | The connected phones: id, name, when each was last used         |
| `hangar phone revoke <id>` | Disconnects one phone: its token stops working at once          |
| `hangar phone serve`       | Publishes the port with `tailscale serve`, or says what is missing first |

None of these run for an agent: like `hangar phone` before them, they are left out of the usage
an agent sees and refused when an agent calls them.

## Pairing codes and device tokens

A pairing code is eight characters from an alphabet with no `0`, `O`, `1` or `I`, so it can be
read out loud. It works once, expires ten minutes after it is made, and is compared in a time
that does not depend on where a guess differs. The server takes at most five wrong codes a
minute, then answers 429 to every code, the right one included, until the minute passes.

A code buys a device token: 32 random bytes as hex, sent once in the answer to
`POST /api/pair`. `config.json` keeps only its SHA-256, under `phone.devices`:

```json
"phone": {
  "enabled": true, "port": 4477, "token": "<64 hex characters>",
  "devices": [{"id": "d3f1a9c0b2e4", "name": "Pixel 8", "token_sha256": "<64 hex>",
               "created": 1796275445337, "last_seen": 1796275505337}]
}
```

`created` and `last_seen` are milliseconds since the epoch; `last_seen` is written at most once
a minute. A device token is accepted on every `/api` route in `X-Hangar-Token`, exactly like
the master token. Disconnecting a device, from the window, `hangar phone revoke` or
`DELETE /api/devices/:id`, removes its hash, and its next call gets 401. Any valid token may
disconnect any device, its own included: a phone that is lost is disconnected from another one.

The master `token` keeps working as before, so a phone set up with the old `?t=` link is not
locked out. The daemon writes it on start when there is none. Changing it in the config and
restarting `hangard` locks out every phone that used it; paired phones keep working, because
their tokens are their own.

## Serving the phone app

The phone app is an Expo project in `apps/mobile`. Its web export goes in a folder called
`phone-web` beside the running `hangard` (or wherever the `HANGAR_PHONE_WEB` environment
variable points). When that folder exists, the server serves it instead of the embedded page:

- every file with its content type (`.html`, `.js`, `.css`, `.json`, `.webmanifest`, `.png`,
  `.svg`, `.ico`, `.woff2`, `.wasm`, `.map` and the other common ones);
- `sw.js` with `Service-Worker-Allowed: /` and `Cache-Control: no-cache`, so the app can
  update itself;
- files under `_expo/static/`, whose names carry a hash, cached for a year;
- any `GET` path with no file extension that names no file gets `index.html`, so the app's own
  router decides what a deep link shows; a missing file with an extension is a 404;
- nothing outside the folder: `..`, a backslash, a drive letter, a share path and hidden files
  are refused, the resolved path must stay inside the folder, and a folder is never listed.

The page gets a Content Security Policy that loads scripts only from the server, allows the
inline styles React Native Web writes, and `data:` and `blob:` pictures. `/api` routes are
never served from the folder. Without the folder, the embedded page described below is served
exactly as before.

### Developing the app against a running Hangar

`expo start --web` serves the app from `http://localhost:8081`, another origin, so the browser
refuses its API calls unless the server allows that origin. List it in the config:

```json
"phone": { "dev_origins": ["http://localhost:8081"] }
```

Only those exact origins get CORS headers, preflight included; an empty list, the default,
sends none.

## The routes

Every route below needs a token, except `POST /api/pair`.

| Route                          | Answer                                                          |
| ------------------------------ | --------------------------------------------------------------- |
| `POST /api/pair`               | `{"code", "name"}` in, `{"token", "device"}` out; 401 wrong code, 410 used or expired, 429 too many tries |
| `GET /api/info`                | `{"version", "api": 1, "host"}`: what the app is talking to     |
| `GET /api/devices`             | The paired phones: `id`, `name`, `created`, `last_seen`, and `current` for the one asking |
| `DELETE /api/devices/:id`      | Disconnects that phone                                          |
| `GET /api/sessions`            | Every session: state, project, branch, unread, asleep, idle time, its pull request and its links, plus his saved views and the unread notice count |
| `GET /api/sessions/:id/chat`   | The conversation, `?n=` turns of it, from the transcript, or only `{"same": true}` when `?known=` is its current `version`. Each turn carries its steps: what the agent thought, and each tool with its arguments and its answer, all clipped by `chat.rs` and drawn closed |
| `POST /api/sessions/:id/say`   | Types a message into that session's terminal                    |
| `POST /api/sessions/:id/wake`  | Starts a sleeping session's shell without typing anything       |
| `POST /api/sessions/:id/unread`| Sets or clears his unread mark, the one `U` sets on the desktop |
| `POST /api/sessions/:id/image` | Saves a photo and tells the agent where it is                   |
| `POST /api/sessions/:id/upload`| Saves any other file the same way                               |
| `GET /api/sessions/:id/commands`| Claude Code's slash commands plus his own skills and commands  |
| `GET /api/sessions/:id/find`   | A file by name, fuzzy, the way `F1` finds one on the desktop   |
| `POST /api/sessions/:id/rename`| Renames the session, or clears the name                        |
| `POST /api/sessions/:id/close` | Closes it, asked twice on the phone first                      |
| `POST /api/sessions/:id/key`   | One key into the terminal, from a fixed list                   |
| `GET /api/sessions/:id/screen` | The terminal, `?n=` lines of it, scrollback included            |
| `POST /api/sessions/:id/pause` | Puts the session on hold, or takes it off hold                  |
| `GET /api/sessions/:id/tree`   | One folder of the session's worktree, with its git marks        |
| `GET /api/sessions/:id/file`   | One file as text, refusing anything that holds secrets          |
| `POST /api/sessions/:id/save`  | Writes a file back, only with the stamp it was read with        |
| `GET /api/sessions/:id/grep`   | ripgrep over the worktree, up to 120 hits                       |
| `GET /api/sessions/:id/define` | Where a name is defined, from the worktree's symbol index       |
| `GET /api/sessions/:id/changes`| What the branch changed, committed and not                      |
| `GET /api/sessions/:id/commits`| The branch's commits, or one commit's files with `?sha=`        |
| `GET /api/sessions/:id/patch`  | One file's diff, of the branch or of a commit                   |
| `GET /api/notices`             | The notifications panel, the same fifty the desktop keeps        |
| `POST /api/notices`            | `read` marks them all read, `clear` empties the panel            |
| `GET /api/worktrees`           | Every worktree of every repository Hangar knows                 |
| `POST /api/sessions`           | Opens a session on one of those worktrees                       |
| `POST /api/worktrees`          | Creates a worktree on a new branch and opens a session on it    |
| `GET /api/chats`               | Every free chat folder, and whether a session is open on it     |
| `POST /api/chats`              | Creates a free chat from `{"name"}` and opens its session       |
| `POST /api/chats/open`         | Opens a session on one of those chats, from `{"path"}`          |

## How it stays out of the main thread

The server runs on its own thread and shares exactly two things with the window, both behind a
mutex: a snapshot of the sessions, which the window publishes on every refresh, and a queue of
actions the phone asked for, which the 500 ms tick drains. An action is a message to type or an
unread mark to set; the server thread owns no pane and never touches a widget. So a request never waits for the window,
and the thread answering it never touches a widget.

A conversation is read straight off disk by that thread, from the transcript Claude Code writes
(see `src/chat.rs`). The snapshot deliberately does not say where that file is: finding it can
mean listing both profiles' project folders, which is not something to do twice a second.

A message to a sleeping session is the one case that waits. A session restored from the config
has a terminal and no agent, so Hangar starts its shell and holds the message for a few seconds:
until the agent takes the terminal, what is there is a bash prompt, and a message typed into a
bash prompt would be run as a command.

## The list

The page opens on `atención`, the first chip: the work he has in hand, in the same three tiers
the sidebar uses, with the reason on each card instead of the state. The window decides what is
in hand and why it waits (`view::in_hand` and `view::waiting_for`) and sends both with the
session; the page repeats the tiers and the five-minute recency step, so the chip and the
sidebar's attention mode never disagree. The rest are chips for everything,
`te necesita`, `sin leer`, `trabajando`, `listas`, `en pausa` and `despiertas`, each with its own
count, plus one box that matches a session's title, project or branch by every word typed. The
chosen chip is remembered in that phone. His saved views come after the built-in chips, with their own names and counts. The phone
applies what decides membership: the states, unread, the project and the two "hide" switches
(the repository's main worktree, and a worktree with no branch). Grouping and the view's own
sort order stay behind, because this is one flat list in one order. Deleting a view on the
desktop drops its chip, and the list falls back to `todas` rather than showing nothing.

`⋯` on a card opens what the desktop does with a
keystroke: open it, mark it unread or read, wake it when it is asleep. Opening a conversation
clears the unread mark, the same as reading it on the desktop does.

## The conversation

A turn is rendered as markdown, because that is what his agents write: headings, bold, both
bullet shapes, numbered lists, quotes, links, tables (which scroll sideways on their own) and
fenced code with its language, a copy button and a wrap toggle. His closing `📍 Estado` and
`⏭️ Te necesito para` lines are lifted into a card at the end of the turn. Each turn carries the
hour it was written, and what the agent thought and ran is folded behind one line so the text is
what is read. Opening that line lists the steps, one row each, and opening a row shows that
tool's arguments as formatted JSON and its answer as a code block, with a failed tool in red.
A thought shows its first line beside the word, so a run of them can be skimmed closed.

**A file named in a message is a tap away.** `src/view.rs:214` in the text opens that file in the
same viewer the tree opens, and what is not a file stays plain text: a command has a space, a
call has parentheses, a version has no letters in its suffix and a branch name is not a path.
**The pictures a message names are drawn** under it, up to eight as one row of thumbnails, each
one opening full size. A photo sent from here, a screenshot pasted into the desktop's box and a
picture an agent took all arrive the same way, as a path in what was said.

**A message is read from where it begins.** Opening a conversation stops the scroll at the first
line of the last message, not at its end, and a message that arrives while he is at the bottom
does the same. After a message of his own the end is the place, because his are short.

**What he sends shows at once.** The bubble appears the moment he taps send, marked `enviando…`,
then `enviado`, and the transcript's copy replaces it when it arrives, matched by its first
words. Typing into the terminal and the transcript catching up take a few seconds he should not
stare at. A message that could not be sent stays red, and a tap puts it back in the box. What he
is writing in a session is kept in the phone's storage, so going to another one and back does
not lose it.

**A poll costs nothing when nothing changed.** Every answer of `/chat` carries a `version`, a
fingerprint of its whole body. The page sends it back as `?known=`, and when the conversation is
still that version the answer is only `{"same": true}`. A message group keeps its node between
polls, so a poll that brings one new message builds one node, and an open step stays open.

Every conversation has its own address, `#s=<session id>`, so the phone's back button leaves the
chat instead of leaving the app and a link can point at one session.

## Sending an image

`＋` in the composer takes a photo or picks one. The page shrinks it to 1600 px and sends it as
base64; the server checks the first bytes really are an image, writes it under
`~/.local/state/hangar/phone-images/<milliseconds>.<kind>` and types a message naming that path,
because Claude Code reads an image when it is handed its path. PNG, JPEG, GIF, WebP and HEIC are
recognised; anything else is refused and nothing is written. The caption, when there is one, goes
above the path in the same message.

## The composer

`＋` opens what can be sent: a photo, any other file, or a slash command. A file goes up as
base64, keeps a cleaned version of its own name under
`~/.local/state/hangar/phone-uploads/`, and the agent is told where it is. The command list is
read from disk on every tap: Claude Code's own commands, the skills in `~/.claude/skills` and
`~/.claude-work/skills`, the commands in their `commands/` folders, and whatever the worktree's
own `.claude` holds. Tapping one writes it into the box, so it is sent like anything else.

`🎤` dictates into the box where the phone's browser supports it, which on Android it does.
Audio is not sent to the agent: Claude Code reads text and images, so what the microphone hears
becomes text in the box, and a recording can still be sent as a file.

A run of turns where the agent only ran tools is folded into one line, because on a phone
twenty of them bury what was actually said.

## Space on a phone

Under 520 px wide every row is a little tighter. Under 500 px tall, which is a phone on its
side, the header loses its second line, the links row goes, and the composer and keys get
thinner. Reading down a conversation puts the links row away; scrolling back up brings it.
The page pads for the notch on whichever side it is, and the composer drops its home-bar gap
while the keyboard is up.

From 760 px wide the list sits beside what is open, 280 px wide on a phone on its side. `☰` in
the header of whatever is open hides it, and the phone remembers that; `\` does the same from a
keyboard.

## The pull request and the links

The window already looks up each worktree's pull request and works out where a session points:
its ticket, from the keys in its name and the `ticket_links` templates in the config, the pull
request, and the repository. Both travel in the snapshot, so the phone shows them without asking
GitHub anything. A card says `PR #12 abierto` under its project, in the four colours the window
uses (open, draft, merged, closed), and the conversation carries the links as a row of real
anchors, so a long press can copy or share one.

The branch's own diff is `Cambios`, which is the same merge-base range the desktop's
`Ctrl+Shift+K` opens.

## Reading code

`Código`, from a conversation or from a card's `⋯`, opens that session's worktree: folders first,
the git mark beside what changed, and a breadcrumb back to the root. A file opens with line numbers that
stay put while the code scrolls sideways, and colour from a small tokenizer that walks the text
instead of guessing with regexes, so a string holding a slash and a comment holding a quote both
survive and a block comment or a template literal keeps its colour across lines. It knows
TypeScript and friends (`ts`, `tsx`, `js`, `jsx`, and close enough for Go, Java, C and C#), Rust,
Python, shell and YAML, CSS and JSON, and types are coloured apart from keywords. The bar under
the title searches inside the file with a count and arrows, changes the size, turns wrapping off
and copies the whole file; the size and the wrapping are remembered in that phone, and wrapping
starts on, which is what a narrow screen needs. The first 4000 lines of it, and nothing over 2 MB.
Tapping a line marks it, which is how a line is pointed at on a screen with no cursor. Fenced code
in a conversation is coloured by the same tokenizer. The box at the top answers in two parts: the files whose
name matches, ranked the way `F1` ranks them, and the lines that match inside files, from the
same ripgrep search the desktop runs. A hit opens the file at its line.

Tapping a coloured name, a function or a type, follows it to where it is defined, which is the
desktop's `F12`. The first tap in a worktree builds the symbol index, thousands of file reads, so
it takes a moment; after that the server answers off a cache it keeps for two minutes, and only
for the last worktree asked about, because a monorepo's index is not small. One definition opens
the file at its line, several are listed in a sheet, and a name nothing defines falls back to
searching for it, exactly as the desktop does when its index comes up empty.

Two things are never served: anything outside the session's worktree, checked by resolving both
paths through the file system so a symbolic link or a `..` cannot walk out, and any file whose
name says it holds secrets (`.env` and its variants except `.example`, `.pem`, `.key`, `id_rsa`,
`.npmrc` and the like). The tree still lists them, marked `secreto`, and refuses to open them.

## Editing a file

`editar` turns the viewer into a field. The bar that replaces the reading one saves, searches and
replaces every occurrence in one tap (the desktop's `Ctrl+H`), and leaves. Leaving with changes
asks twice on the same button rather than opening a dialog, because a modal freezes the page and
a back swipe is too easy to hit.

A save sends the file's stamp, the modification time and length it was read with. The server
refuses the write when that no longer matches, so a tab left open on the phone cannot overwrite
what the agent wrote in the meantime. It also refuses a path outside the worktree, a name that
says it holds secrets, and a file that does not exist: this route edits, it never creates. The
window needs no telling: its 500 ms tick already asks the open editor to re-read a file that
changed underneath it.

A file shown cut off at 4000 lines has no `editar` button, because saving what is on screen
would delete the rest, and neither does a file the file system marks read only.

## Starting work

`＋` in the list header opens every worktree Hangar knows, grouped by project, with the ones that
already have a session marked. Tapping one opens a session on it, exactly as `+ sesión` does, and
the phone follows it into the conversation as soon as the window has it. The second tab takes a
branch name and creates the worktree first, the same `git worktree add` the desktop runs, which
fetches and so takes a few seconds.

Both routes only accept a path the window published. A request naming any other directory is
refused: these start a shell and run git, and the phone does not get to choose where.

The third tab, "Chat libre", lists the free chats, conversations kept outside any project in
`~/hangar-chats/<name>`. Tapping one opens it with its last conversation, or shows its session
when one is already open. Typing a name offers "Nuevo chat", which sends only the name: the
window makes the folder under its own chats folder, so the phone never names a path. A taken
name is refused at once with 409. Chats are published apart from the worktrees, so
`POST /api/sessions` and `POST /api/worktrees` refuse a chat folder as they refuse any other path.

## Which Claude account

Nothing changes from the desktop: Hangar unsets every inherited `CLAUDE_*` marker before starting
a pane, so a new session runs his own launcher and asks, exactly as a terminal does:

```text
+-- Claude account --------------------------------
| account : personal [personal]
| config  : default (~/.claude)
+--------------------------------------------------
[Enter] = personal   |  1) personal  2) work   |  n = cancel
Account?
```

That question lives in the terminal and never reaches a transcript, which is why a session with
no transcript, and any session that is asking for him, carries the last 24 lines of its screen.
The conversation does not print them: it shows a row with `Ver terminal`, which opens the
terminal screen, and the keys to answer with.

**The account question is answered with a button.** Hangar reads the line under the cursor of
every started session, one row and so cheap, and a session whose line starts with `Account?`
is published with `account: true`. Its card says `elegí cuenta`, the conversation shows one
button per account the wrapper offers with the suggested one lit, and the list opens with a bar
counting them and a `Usar la sugerida en todas` button, which sends Enter to each one. That bar
is for the moment after Hangar restarts, when every session it reopens stops on this question.
A choice is sent as its digit, the same as typing `1` or `2` and Enter.

Answering needs keys and not only text, so that row has `Enter`, `Esc`, the
arrows, `Tab`, `Shift+Tab` and `Ctrl+C`. Enter alone takes the default account; `1` or `2` typed
in the box and sent picks the other one. The server accepts only those ten keys by name, because
the route writes raw bytes into a terminal. Checked end to end on 2026-11-01: a session opened
from the phone on `~/code/hangar`, its account box read from the phone, `Enter` sent, and Claude
Code came up in that worktree.

## The terminal

`Terminal`, from a conversation or from a card's `⋯`, shows the session's terminal as it is
drawn: nothing filtered, the frames and the blank lines included, 120 lines at first and up to
400 with `más líneas`. The same ten keys sit under it, so a prompt is answered from there. The
view follows the bottom while it is already at the bottom, and stays put when it is not, so
reading something further up is not fought over by the poll.

Only the window can read a terminal, so this cannot be answered by the server alone. Asking for
one writes down which session the phone is reading; the window reads exactly that one on its
500 ms tick and publishes the text; the next poll picks it up. So the first call after opening
comes back `ready: false` with nothing in it, which is what the "esperando a la ventana" line
says. The interest expires fifteen seconds after the last request, so a phone left on another
screen stops costing a screenful of text twice a second, and a terminal nobody is looking at
costs nothing at all.

This is separate from the few lines a conversation shows under `la terminal, ahora mismo`: those
are filtered down to what is worth reading and only appear when there is no transcript or the
session is asking for him.

## Notices

`🔔` in the header opens the notifications panel, the desktop's `Ctrl+Shift+I`: the last fifty
things a session did while he was looking elsewhere, newest first, unread ones marked. Tapping
one opens that conversation, and the two buttons mark them all read or empty the list, which the
window applies on its next tick. The unread count rides on the session list, so the bell is live
without polling a second route.

Inside that panel, `avisos del teléfono` asks the phone for permission once. From then on, a
session turning to `te necesita` while the page is running buzzes the phone, and the installed
app carries a badge with how many need him or are unread. A tap on the notice opens that
conversation. This is the phone noticing, not the laptop pushing: real push is the task below.

## What the desktop still has and this does not

Nothing it does to a session. What is left is the window's own furniture, which has no meaning
on a phone or in a browser tab: the sidebar and panel modes, the tab strip, the font size of a
terminal, full screen, opening a worktree in VS Code, adding a repository and setting a project
icon. The palette's commands are all reachable as screens of their own, so there is no second
box that searches them. Everything else the desktop does to a session is here: open, rename, pause, mark
unread, close, read the conversation, answer it, read its terminal and answer a prompt in it,
read and edit the code, follow a name to where it is defined, search it, and read the branch's
changes and commits.

The desktop has no branch switcher either, so there is nothing to carry over: both sides create
a worktree on a new branch instead.

## What is not there yet

Push while the app is closed. The page buzzes the phone when it is running, foreground or
background, but a page the phone has frozen cannot notice anything. That needs a web push
subscription, a VAPID key pair and the encryption that goes with it, and it is the next task in
`odd/tasks/phone-client.md`.
