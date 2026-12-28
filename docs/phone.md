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
| `GET /api/info`                | `{"version", "api": 1, "host", "dictation"}`: what the app is talking to, and whether the dictation engine is installed |
| `POST /api/dictate`            | A 16 kHz mono WAV in base64 (`{"data"}`) as `{"text"}`, by the engine of `voice`; 503 when it is not installed |
| `GET /api/devices`             | The paired phones: `id`, `name`, `created`, `last_seen`, and `current` for the one asking |
| `DELETE /api/devices/:id`      | Disconnects that phone                                          |
| `GET /api/sessions`            | Every session: state, project, branch, unread, asleep, idle time, its pull request and its links, plus his saved views, the unread notice count and `desktop`, the list as the window's sidebar shows it. `?known=` and `?wait=` hold it until something changes (see "News arrives by itself") |
| `GET /api/agents`              | The subagents at work and the last twenty of each session to end in twelve hours, or only those of `?session=`: `name`, `kind`, `state` (`running`, `finished`, `failed`, `stopped`), what it does now, `startedMs`, `lastMs`, and `quiet` when it wrote nothing for 15 minutes |
| `GET /api/sessions/:id/chat`   | The conversation, `?n=` turns of it, from the transcript, or only `{"same": true}` when `?known=` is its current `version`, held up to `?wait=` seconds. Each turn carries its steps: what the agent thought, and each tool with its arguments and its answer, all clipped by `chat.rs` and drawn closed. The first turn that answers a finished background task carries `notice`, its title and whether it failed |
| `POST /api/sessions/:id/say`   | Types a message into that session's terminal                    |
| `POST /api/sessions/:id/choose`| Answers the numbered question on the terminal, from `{"digit", "label"}`; 409 when that question is no longer there or a key is still on its way |
| `GET /api/sessions/:id/evidence`| The images, videos and PDFs the session produced, newest first, the files its messages name by their whole path (`downloads`), and its artifacts |
| `GET /api/sessions/:id/download`| One of the files under `downloads` in that answer, `?path=`, up to 100 MB; any other path is 404 |
| `GET /api/sessions/:id/media`  | One of those files, `?path=`, whole or by `Range`; any other path is 404 |
| `POST /api/sessions/:id/wake`  | Starts a sleeping session's shell without typing anything       |
| `POST /api/sessions/:id/unread`| Sets or clears his unread mark, the one `U` sets on the desktop |
| `POST /api/sessions/:id/image` | Saves a photo and tells the agent where it is                   |
| `POST /api/sessions/:id/upload`| Saves any other file the same way                               |
| `GET /api/sessions/:id/commands`| Claude Code's slash commands plus his own skills and commands  |
| `GET /api/sessions/:id/find`   | A file by name, fuzzy, the way `F1` finds one on the desktop   |
| `POST /api/sessions/:id/rename`| Renames the session, or clears the name                        |
| `POST /api/sessions/:id/close` | Closes it, asked twice on the phone first                      |
| `GET /api/sessions/:id/agent`  | The agent's model and permission mode, the accounts, and whether it can be forked |
| `POST /api/sessions/:id/mode`  | `{mode}`: Shift+Tab until the terminal says that mode; 409 while a question is on screen |
| `POST /api/sessions/:id/fork`  | Opens a copy of the conversation as another session, and answers its id |
| `POST /api/sessions/:id/account`| `{account}`: a new conversation in the same folder on that account, and answers its id |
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
| `GET /api/sessions/:id/live`   | The terminal with its colours and cursor, `?n=` rows of it; held with `?known=` and `?wait=` |
| `POST /api/sessions/:id/type`  | `{text}` into the terminal as it is; only an unlocked phone     |
| `POST /api/sessions/:id/fit`   | `{cols, rows}` for an empty terminal; only an unlocked phone    |
| `POST /api/terminals`          | `{session?}`: an empty terminal in its folder, or the home one; only an unlocked phone |
| `GET /api/lock`                | Whether this phone asks for Face ID, whether it is open, and its key's id |
| `POST /api/lock`               | `{"do": "challenge"}`, then `on` or `open` with the phone's answer; `close`, `off` |
| `GET /api/push`                | The key a browser subscribes with, and whether `?endpoint=` gets notices |
| `POST /api/push`               | `{"do": "on"}` with a browser's subscription, `off`, or `test` for one notice to this phone |
| `POST /api/computer`           | "Mi computadora": answers its session's id, opening it when there is none, and sends it `prompt` |
| `GET /api/worktrees`           | Every worktree of every repository Hangar knows                 |
| `POST /api/sessions`           | Opens a session on one of those worktrees. Here, in `POST /api/worktrees` and in `POST /api/chats`, `prompt` is the new session's first message, and `asked` in the answer says Hangar will send it |
| `POST /api/worktrees`          | Creates a worktree on a new branch and opens a session on it    |
| `GET /api/chats`               | Every free chat folder, and whether a session is open on it     |
| `POST /api/chats`              | Creates a free chat from `{"name"}` and opens its session       |
| `POST /api/chats/open`         | Opens a session on one of those chats, from `{"path"}`          |

## News arrives by itself

The app keeps one request open for the list and one for the conversation on screen. It sends the
`version` it has as `?known=` and how long it can wait as `?wait=` (at most 20 seconds, under the
limit of the proxies in between). While nothing changes the server holds the request; each time
the daemon publishes, or a transcript grows, it looks again and answers. So a change shows
within about half a second, which is how often the daemon publishes, instead of at the next poll.

The list's `version` leaves out the idle times and the terminal tails, which move on their own;
the app asks for the whole list once a minute so the ages on the cards move too. At most 16
requests are held at once, and the ones past that are answered straight away. A phone
disconnected while its request was held gets 401.

The app gives a request that is not held 8 seconds, and drops whatever was in flight when it
comes back to the front, because iOS freezes a web app in the background with its request half
done. After two failures in a row it says what to look at: the phone has no internet, the
computer does not answer, or the computer answers and Hangar does not. With a Hangar from before
`?wait=`, it asks every 1.5 to 5 seconds instead.

## What keeps it quick

- **Compressed answers.** Text of 1 KB or more goes as gzip to whoever sends `Accept-Encoding`.
  Pictures, videos and parts of a file go as they are.
- **The list opens from the phone.** The last list is stored without the terminals' text, drawn at
  once, and corrected when Hangar answers. Disconnecting the server erases it.
- **The app opens from the phone.** The service worker (`apps/mobile/public/sw.js`) keeps the page
  and every bundle listed in `shell.json`, which `npm run export:web` writes. Opening the app does
  not wait for the VPN or the computer. It then looks for a new version, keeps it only once all of
  it arrived, and reloads if that took under 4 seconds; otherwise the next opening shows it.
- **Pictures come at the size they are drawn.** `&w=` on a picture's address asks for a copy at
  most 480 or 1600 pixels wide (`crates/hangar-core/src/thumbs.rs`), made once and kept in up to
  48 MB of memory. "Abrir original" still gets the file itself.
- **A picture, video or PDF is downloaded once.** Each goes with an `ETag`, so the phone asks if its
  copy is still good and gets a 304. With `&v=`, the file's time from the evidence list, it does
  not even ask for 30 days. A file already listed is served without reading the transcript again.
- **Conversations stay in memory.** The last 12 open with nothing to wait for, and the ones that
  need him are read before he opens them. Only the end is drawn first; what is above comes after.
- **Only what changed is drawn.** `src/lib/keep.ts` keeps the object of every session that looks
  the same, and the text being typed lives outside the screens (`src/state/draft.ts`).

## The app's screens

**Upright**, one thing at a time. The list has the view's name on top, four lights that count and
filter (needs you, working, unread, done), and a floating bar to ask for something new. A session
that asks a numbered question shows it on its card with the answers as buttons. Inside a session
the title takes one 22 px line and the four tabs (Chat, Cambios, Evidencia, Detalles) one 42 px
row, and the message box is one line that grows; quick requests, photos, files and commands are
all behind its `+`. With the keyboard open the tabs row goes too.

**Turned sideways**, from 640 px wide, two things at a time. The list sits beside the last
conversation he opened. A session full screen has its tabs as a 52 px strip of icons on the left,
and Cambios, Evidencia or Detalles open beside the conversation, so a line of code can be
commented while reading. iOS reports the camera's margin on both sides;
`src/platform/notch.web.ts` reads which side it is on and gives the other one back.
`src/state/layout.ts` is the only place that decides all this.

- **Cambios:** the pull request with its checks and review, then each file with its lines. A tap
  on a line writes a comment, and the comments go to the agent as one message naming each file,
  line and its code. The circle marks a file as seen until its line counts change. "Integrar"
  asks the agent to merge; the phone never merges by itself.
- **Evidencia:** `evidence.rs` lists the files the agent named in its messages that exist and were
  written after the conversation started. The server serves only those, checked by their first
  bytes. The documents are the Markdown files the branch changed.
- **Chat:** a `hangar` block (options, figures, charts, steps, a flow) is drawn, as on the desktop
  (`src/lib/blocks.ts`). What the agent says about a background task that ended folds to one line,
  unless it is a long last word, which is the report he waits for. The captures and the pull
  request are cards at the end.
- **Session cards:** tall by default, with all the session says, its pull request and the context
  used. "Tarjetas altas" in the view's menu makes them short.
- **Subagentes:** a line on the list, on a session's card and over its conversation says how many
  subagents work, since when, and how many wrote nothing for 15 minutes. A tap lists them with
  what each one does now, and the ones that ended in the last twelve hours. A quiet one may be on
  a long command, so the app says how long it has been and does not call it stuck.
  `hangar_chat::crew` decides who works: one whose session started again after its last line does
  not, although Claude Code never wrote that it ended.
- **Detalles:** context used, project, branch, model, terminal, files and commits.

`choices.rs` reads the question off the end of the terminal, a numbered menu with its pointer.
Answering sends the digit only while the same question is still on screen.

An older `hangard` does not send some of this. The app then leaves out the answers, counts and
checks, shows the pictures the messages name as evidence, and leaves the first message of a new
session in its box to be sent with one tap.

## How it stays out of the main thread

The server runs on its own thread and shares two things with `hangard`, both behind a mutex: a
snapshot of the sessions, published on every refresh, and a queue of actions the phone asked
for, which the 500 ms tick drains. An action is a message to type or an unread mark to set. So a
request never waits for the tick.

What cannot wait for the tick goes through the `Terminals` trait of
`crates/hangar-core/src/phone.rs`: reading a running terminal's screen and writing into it.
`hangard` implements it over its own terminals (`Running` in `crates/hangard/src/phone.rs`).

A conversation is read straight off disk by that thread, from the transcript Claude Code writes
(see `src/chat.rs`). The snapshot deliberately does not say where that file is: finding it can
mean listing both profiles' project folders, which is not something to do twice a second.

A message to a sleeping session is the one case that waits. A session restored from the config
has a terminal and no agent, so Hangar starts its shell and holds the message for a few seconds:
until the agent takes the terminal, what is there is a bash prompt, and a message typed into a
bash prompt would be run as a command.

## The list

The app in `apps/mobile` opens on `Mi escritorio`: the window's sidebar as it is now, with its
filters, headings, order and pinned sessions. The daemon builds it, and each saved view, with the
same functions the window uses (`view::arranged`), so the phone holds no copy of the rules. The
one difference is that the window waits to reorder while the pointer is on its list. The title
lists every view with its count. The rest of this section is the embedded page.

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
does the same. The app also remembers where he was reading in each conversation: when he left
before the end, it opens there. After a message of his own the end is the place, because his are short.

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
in every other account's folder (`~/.claude-work/skills`), the commands in their
`commands/` folders, and whatever the worktree's own `.claude` holds. Tapping one writes it
into the box, so it is sent like anything else.

`🎤` dictates into the box, with a bar that shows it listens and buttons to finish or cancel. The
browser's own recognition writes the words as he says them. An app on an iPhone's home screen
records instead, up to 3 minutes, and the computer's dictation engine (`docs/voice.md`) turns
the recording into text; so does any browser whose recognition is missing or refuses.
Audio is not sent to the agent: Claude Code reads text and images, so what the microphone hears
becomes text in the box, and a recording can still be sent as a file.

A run of turns where the agent only ran tools is folded into one line, because on a phone
twenty of them bury what was actually said.

## The iPhone's screen

Installed on the home screen, an iPhone reports a page height that stops short of the bottom
edge, so `public/index.html` sizes the app with `100vh` there and `100dvh` in the browser. The
keyboard covers a web page without resizing it; `src/platform/viewport.web.ts` gives the app the
height that is left, so the message box stays above it. Icons are the window's own font,
`assets/fonts/Lucide.ttf`, drawn in one colour by `src/components/Icon.tsx`.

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

## "Mi computadora"

The first row of the list, above every group. It is one agent in his home folder, for what has no
project: finding a file, seeing what fills the disk, changing a setting. The first tap asks what
he needs, with examples; from then on the row is that session, and its messages, questions and
permissions work as in any other. Its id is `phone.computer` in `config.json`; closing the session
makes the next tap open a new one.

His first message carries a line asking the agent to write the whole path of a file he asks for,
because that is what makes a file downloadable. In any session, a file that exists and that an
agent's message names by its whole path shows at the end of the conversation while that is the
last answer, and in `Evidencia` afterwards. A tap brings it and opens the phone's share sheet, to
save it or send it on. When bringing it takes longer than iOS lets a tap last, the row says so
and a second tap opens the sheet.

What never goes out, whoever names it: `.env` files, keys and certificates, the credential files
of common tools and browsers, anything inside `.ssh`, `.gnupg`, `.aws`, `.azure`, `.kube` or
`.docker`, and Hangar's own settings (`holds_secrets` in `crates/hangar-core/src/phone.rs`). The
same list guards the file viewer. Searching by name and by text is off in this session: it would
read the whole home folder, and the agent does it better.

## Controlling the agent

`Controlar al agente`, in a session's `⋯` and in the composer's `＋`, opens a sheet with what the
agent runs with. While it works, the composer's send button is a stop button until he writes.

- **Stop** sends Escape, the same as in the terminal.
- **Model and effort** send `/model opus` or `/effort high` as a message. Claude Code answers in
  the conversation.
- **Permissions** shows the mode its status line names and lights it. Claude Code has no command
  for it, only Shift+Tab, which goes to the next one. `hangard` presses it and reads the screen
  until the line says the chosen mode, so the agent passes through the ones in between for about
  a tenth of a second each. It presses nothing while that line is covered: on a question,
  Shift+Tab is an answer (`crates/hangar-core/src/permission_mode.rs`). A mode the agent never
  shows, such as `Sin permisos` in one started without it, is refused with the mode it had.
- **Fork** opens a session with a copy of the conversation, as the desktop does.
- **Another account** starts a new conversation in the same folder, because Claude Code does not
  resume a conversation of one account on another. The accounts are those of
  `~/.claude-accounts.json`.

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
drawn, with its colours and its cursor: nothing filtered, 200 rows at first and up to 600 with
`más líneas`. The same ten keys sit under it, so a prompt is answered from there. The view
follows the bottom while it is already there, and stays put when he scrolled up to read.

It is live. The phone keeps one request open (`?wait=`), and the server's thread looks every
50 ms at when the program last wrote. It reads the grid only after it wrote, so a terminal that
is still costs next to nothing, and one nobody looks at costs nothing. The rows travel as runs
of text with a colour (`crates/hangar-core/src/terminal/drawn.rs`), not as the program's bytes,
so the phone needs no terminal of its own.

**Typing.** With Face ID on (next section), a box sends a line with Enter or without it, and the
keys a phone lacks join the row: `^D`, `^Z`, `^L`, `^R` and the pages. `Abrir una terminal
en esta carpeta`, in a session's `⋯`, and `Solo una terminal`, in a new request, open an empty
terminal, which takes the width of the phone while no window has it open. An agent's terminal
keeps the computer's size, because its program would redraw for both.

Messages, files and keys sent to an empty terminal need the open lock as well, since its shell runs
whatever it gets.

`GET /api/sessions/:id/screen` is the older way, plain text published by the 500 ms tick, and the
embedded page still uses it.

This is separate from the few lines a conversation shows under `la terminal, ahora mismo`: those
are filtered down to what is worth reading and only appear when there is no transcript or the
session is asking for him.

## Face ID

`Pedir Face ID para abrir Hangar`, in Settings, closes the app to whoever holds the phone. It
asks when the app opens and when it comes back after 5 minutes away. A fingerprint or the phone's
own code serves too: the phone decides how it recognises him.

- **How it is checked.** The browser (WebAuthn) makes a key pair that stays in the phone, and
  Hangar keeps the public half in the device's record, `lock` in `config.json`. To open, the
  phone signs a random challenge of the server's, which it only does after recognising him. The
  server checks the signature, the address and that the person was recognised
  (`crates/hangar-core/src/unlock.rs`), and answers with a word that goes with every request
  after that, in `X-Hangar-Unlock` or `?u=` for a picture. Until then that phone's token gets
  423 on every route but the lock's own, so taking the token out of the phone is not enough.
- **How long it lasts.** At most 12 hours, only in the server's memory: restarting `hangard` asks
  again.
- **What it needs.** A phone paired with a code, not the old `?t=` link, and an https address,
  which Tailscale gives. The key works only for the address it was made at.
- **Why typing needs it.** A free line in a terminal is as much as sitting at the computer. The
  ten fixed keys and the messages to an agent do not need it.
- **If it is lost.** Disconnect the phone from the computer, or from its own lock screen, and
  pair it again.

It does not protect against somebody who already took the token of a phone that has no lock: they
could turn one on with a key of their own. Disconnecting the phone ends that. Notices still show
on the phone's lock screen; iOS has its own setting to hide them.

## Notices

`🔔` in the header opens the notifications panel, the desktop's `Ctrl+Shift+I`: the last fifty
things a session did while he was looking elsewhere, newest first, unread ones marked. Tapping
one opens that conversation, and the two buttons mark them all read or empty the list, which the
window applies on its next tick. The unread count rides on the session list, so the bell is live
without polling a second route.

While the app is open, a session turning to `te necesita` buzzes and beeps, and the installed
app's icon carries how many need him or are unread. Settings turns that off.

### With the app closed

`Avisame cuando un agente me necesita, aunque la app esté cerrada`, in Settings, sends the same
notice to a phone whose app is not running. A second switch adds the agents that finish, and a
button sends one to try it. On an iPhone it needs iOS 16.4 or later and the app added to the home
screen, because Safari gives web pages no notices otherwise; Settings says so when it is missing.

- **How it travels.** The phone's browser hands Hangar an address at its maker's push service
  (Apple, Google, Mozilla or Microsoft) with two keys. `hangard` encrypts each notice for that
  phone (RFC 8291) and signs it with a key of its own (VAPID), then hands it to the service with
  the system's `curl`. The service sees that a notice went by, never what it says
  (`crates/hangar-core/src/push.rs`).
- **Where it may go.** Only to those four services, over https. A phone cannot make the computer
  call any other address.
- **When it is not sent.** A notice waits 8 seconds. It is dropped when the session no longer
  needs him by then, or when he opened it on the computer. With "No molestar" on, none is sent.
  It is sent even with the app open: iOS freezes the app without telling anybody.
- **What a tap does.** It opens that session. The payload is the declarative one iOS 18.4 draws
  without running the app's code; `public/sw.js` draws it on every other browser.
- **Where it is kept.** `phone.push_key` and `phone.push` in `config.json`. Disconnecting a phone
  removes its subscription, and so does a push service that says the address is dead.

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
