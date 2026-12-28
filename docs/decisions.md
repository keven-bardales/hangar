# Decisions

Each entry records a choice that shapes the code, why it was made and what would change it.

## The phone holds a request open instead of a WebSocket

**Problem:** the phone asked every 3 to 8 seconds, so it always showed the past, and a request
frozen by iOS stopped it from asking again.

**Decision:** `?wait=` on the two routes that matter. The server keeps the request until its
answer would be different (`docs/phone.md`, "News arrives by itself").

**Not chosen:** a WebSocket or server-sent events. The server is hand-written HTTP with one
thread per connection and no dependency; both would add a second protocol and their own
reconnection, for the same half second the daemon's tick already takes.

**Would change if:** the phone has to show an agent's text as it is written.

## The phone asks the agent to merge

**Problem:** the phone shows a pull request with its checks, and merging is the next thing to do.

**Decision:** "Integrar" sends the session a message asking it to merge if the checks pass and
there are no conflicts. Hangar runs no `gh pr merge` for the phone.

**Not chosen:** a merge route on the server. It would give a lost phone the power to change a
main branch directly, and Hangar would need each repository's own merge rules, which the agent
already follows.

## GTK4 and VTE instead of gpui

**Problem:** the first version used gpui, Zed's UI framework, with the `gpui-terminal`
crate. That crate had no scrollback or text selection, typing into Claude Code froze the
view, and on GNOME Wayland the window had no title bar unless the app drew its own.

**Decision:** rebuild on GTK4 with VTE, through the `gtk4` and `vte4` crates. VTE is the
terminal engine of Ptyxis and GNOME Terminal, so scrollback, selection, input and rendering
match the system terminal, and GNOME draws the window controls.

**Not chosen:** forking Ptyxis. It uses the same engine, so it would not be faster, and it
is a large C codebase to maintain.

**Would change if:** Hangar needs to run outside Linux, where VTE is not available.

## One process, no daemon

**Decision:** panes are child processes of the Hangar window, so closing the window ends
the agents. This keeps the first version small.

**Would change if:** losing agents on close becomes a problem. See the roadmap entry on
keeping sessions alive. That is now under way: `hangard` (see `docs/daemon.md`) owns the
terminals, and the window stays a single process until it becomes the daemon's client.

## The daemon reads its terminals itself

**Decision:** `hangard` reads each PTY with its own loop instead of `alacritty_terminal`'s
`EventLoop`, parsing and passing the bytes to clients under the grid's lock.

**Why:** clients need the raw bytes the program wrote, which `EventLoop` keeps to itself, and a
client attaching mid-stream must get a snapshot and then exactly the bytes after it. Teeing the
bytes outside the lock would lose or repeat the ones read between the snapshot and the subscribe.

**Would change if:** `alacritty_terminal` exposes the bytes it reads.

## State reported by the agent, guessed only as a fallback

**Decision:** the agent reports its own state. A Claude Code hook runs
`hangar status working|needs-you|done`, which writes one word to
`~/.local/state/hangar/status/<pane-id>`, and the 500 ms tick reads it. When no file is there,
Hangar falls back to the old guess: working while the screen changed in the last 2.5 seconds,
needs you on a bell, done otherwise.

**Why:** the guess cannot separate the two states that matter most. A session waiting for an
answer and a session that finished its turn both sit with a still screen, and not every
question rings the bell. Screen activity can only say "something moved recently".

**Why a file and not a socket:** the same reason renames use one, and the tick already reads
that directory.

**Cost:** the user has to merge three hooks into `~/.claude/settings.json` and put `hangar` on
the PATH. Until then the states are approximate, which is no worse than before.

This supersedes the earlier decision to infer status from screen activity alone.

## A state light changes slowly on the way out

**Decision:** in the fallback guess, a session becomes `working` as soon as the screen changes,
but needs 7 seconds of quiet to become `done`, against 2.5 seconds for one that was already
quiet.

**Why:** an agent redrawing every few seconds kept crossing a single 2.5 second line in both
directions, so the dot blinked green, grey, green. A light that changes twice a second carries
no information and costs attention, which is the opposite of what it is for.

**The real fix is upstream:** with the hooks installed the state is reported, not guessed, and
hysteresis never comes into it. A `SessionStart` hook reports `done` the moment a session
opens, so a restored pane is not left guessing until the first prompt.

## Pausing is the user's, never the agent's

**Decision:** `en pausa` is set from the app with `Ctrl+Shift+P` and persisted per session.
`hangar status paused` is refused, and `status::reported` throws away a `paused` it reads from
a file.

**Why:** pausing means "I am not looking at this one". An agent reporting itself paused would
hide a session the user never parked.

## A sidebar of sessions, with the tree in a picker

**Decision:** the sidebar lists only the sessions the user started. Repos and worktrees moved
into the picker behind `+ nueva sesión`.

**Why:** with 19 repos and several worktrees each, the tree was mostly rows the user never
opened, and his sessions, the thing he actually switches between, were leaves inside it.

**What it cost:** starting a session is one click further away. The picker keeps `+ worktree`
and `+ repo`, so no capability was lost, and it is searchable by project, folder or branch.

## Pull requests through the `gh` command

**Decision:** `src/pr.rs` runs `gh pr view --json number,state,isDraft` in the worktree, on a
worker thread, every 90 seconds, and only for worktrees that hold a session.

**Why `gh`:** it already holds the user's GitHub credentials. Talking to the API directly
would mean a token in Hangar's config and an HTTP client as a dependency.

**Why only those worktrees, and never the main checkout:** every lookup is a network round
trip. Across 19 repos it would be a burst of calls for rows nobody is looking at, and the main
branch is what pull requests target rather than something that has one.

**Every failure is silent:** no pull request, no `gh`, no network and no GitHub remote all
mean the same thing to the row, which is that it shows no badge.

## Several GitHub accounts, found by asking

**Decision:** Hangar lists every `gh` credential directory it can find (`~/.config/gh`, then any
`~/.config/gh-*` holding a `hosts.yml`) and, for each worktree, calls `gh` with `GH_CONFIG_DIR`
set to each one until an account answers. Which account answered is remembered, so later scans
ask that one first and cost a single call.

**Why not switch accounts:** `gh auth switch` changes the active account globally. The user has
repos belonging to different accounts open at the same time, so there is no single right answer
to switch to.

**Why ask instead of mapping the owner:** the remote's owner does not say who can see the
repository. A personal account can be a member of an organization, which is exactly the case
here: a personal account reads an organisation's repos fine. Trying and remembering
needs no configuration and corrects itself when access changes.

**Cost:** a worktree whose account is not known yet costs up to one call per account, once.

## The editor stays its own window

**Decision:** Hangar launches VS Code on the session's worktree with plain `code <folder>`,
from a button in the session header and `Ctrl+Shift+E`. It does not try to contain it.

**Why not embed it:** Wayland does not let a client draw into or over another client's
surface, on purpose. XEmbed is X11-only, `GtkSocket` and `GtkPlug` were removed in GTK 4, and
the proposal to embed foreign surfaces in wayland-protocols was discussed and rejected. The
only remaining route is running a nested Wayland compositor inside the window, which is far
more work than the whole application so far and fragile besides.

**What is left is coordination:** no `-n`, so the folder already open is focused instead of
opening a second window, which is what makes one worktree feel like one place. Tiling the two
windows is the compositor's job and the user's keystroke; a client cannot position itself on
Wayland either.

## Renames through files

**Decision:** `hangar rename <name>` writes `~/.local/state/hangar/rename/<pane-id>` and
exits; the app picks it up on the next tick and deletes the file. A file needs no socket,
no running server and works from any shell or agent inside a pane.

## Same worktree layout as Orca

**Decision:** new worktrees go to `~/orca/workspaces/<repo>/<name>`, Orca's layout, so both
apps see the same worktrees while the user moves from one to the other.

## Hangar ships its own colour scheme

**Decision:** `theme.rs` holds a GtkSourceView style scheme as a string, writes it to
`~/.local/state/hangar/styles` on startup, and `main.rs` adds that folder to the default
`StyleSchemeManager`. The editor and every patch pane ask for `hangar-dark` and fall back to
`Adwaita-dark`.

A scheme cannot be shipped any other way: GtkSourceView keeps the ones it has inside the
library, and the manager only reads folders. Writing the file on every start means changing a
colour here changes it everywhere, with nothing for the user to install or delete.

**The managers must be the default ones.** `LanguageManager::new()` and
`StyleSchemeManager::new()` each build a manager that is dropped at the end of the statement,
while the `Language` it handed out lives on in the buffer. Highlighting is set up lazily, so by
the time a buffer asked for its engine GtkSourceView answered
`_gtk_source_language_create_engine() is called after language manager was finalized` and drew
every file in one colour. The editor had looked plain for that reason, not for lack of a theme,
and a search path appended to the default manager was invisible to a manager built on the spot.

## A patch is filled by a text tag, not by its scheme

**Decision:** `editor::fill_patch` reads the patch line by line and applies a tag with a
`paragraph-background` to each added, removed, hunk and header line.

A style in a scheme paints behind the characters and stops where the line's text ends, which
leaves a ragged edge instead of the block of colour a diff is read by. `paragraph-background` on
a `GtkTextTag` fills the line across the view, the way GitHub shows it. The scheme still colours
the text itself, so the two work together.

## The state waits for Enter

**Decision:** the first key typed into a pane holds the state the card is showing, and `Enter`
releases it. A hold with no key for two minutes releases itself.

The user writes a prompt a line at a time, and every letter echoes into the terminal, which is a
screen change, which is the only thing the guess has to go on. The card therefore said
*trabajando* while nothing was running and settled back to *listo* between sentences. Holding it
until the prompt is sent is what he asked for, and it costs nothing when the hooks report.

## A card only moves when its state changes

**Decision:** the default order is `Attention`: sessions in *te necesita* first, the one that
asked last on top, everything else in the order it was opened. Every other order breaks its ties
the same way.

The old default ordered by the agent's last redraw. Claude Code redraws its spinner
continuously, so working sessions swapped places several times a second, a right click that
focused a pane lifted it to the top, and the sidebar was rebuilt on every tick to show it. The
information was real and nobody could read it. Ordering on state alone keeps the one thing worth
a jump and removes the rest.

## The hover card reads the terminal, because nothing else knows

**Decision:** the card shows the last eight lines of the session's screen, read through VTE
around the cursor, filtered by `context.rs` and rewritten on each tick while the card is open.

A hook reports a state and nothing more, so "te necesita" cannot say what it needs. The text is
on the screen, and the screen is the only place it is. Reading around the cursor rather than the
whole buffer keeps it cheap enough to do twice a second: the scrollback is thousands of lines
and the cursor is where the agent is writing, so the window follows the work even when the
session has been scrolled up.

The filtering is its own GTK-free module because it is guesswork about another program's
drawing and guesswork needs tests. A line of frame characters carries nothing and goes; the
text inside a frame stays, since Claude Code asks its questions inside a box.

## A restored session sleeps until it is opened

**Decision:** `restore_panes` builds every pane with `Pane::asleep`, a terminal with no process
behind it. `Pane::start` runs when the session is selected or typed into, and start-up puts the
first card on screen through `select_inner(id, false)`, which does not wake it.

Reopening Hangar used to start eleven agents at once, each resuming its conversation: minutes of
load, tokens spent on sessions nobody was going to read, and every card stuck on *trabajando*
while they did it. Sleeping also keeps the states: `status::clear` moved from building the pane
to starting it, so the file each agent's hook last wrote is still there and still what the card
shows.

A terminal with no child draws nothing, which reads as a broken pane, so a sleeping one is fed
one dim line saying what it is waiting for. `start` resets the terminal before spawning, so that
line is gone when the agent writes its first.

## One box on Ctrl+K, and one fuzzy matcher behind every picker

**Decision:** `Ctrl+K` opens a single list of sessions, saved views, worktrees with no session
on them, and the commands worth running from anywhere. It ranks with `files::score_text`, which
is the file picker's own matcher over a plain string instead of a path.

The app had a picker per thing, each behind a different key: files on `F1`, worktrees inside
"+ nueva sesión", views inside the options popover, everything else only as a shortcut to
remember. One box means one key to remember, and typing `crt` finds "corriendo los tests" the
same way it finds `src/commits.rs`, because it is the same code doing it. A second matcher would
have drifted from the first within a month.

Two things it costs. The agent loses `Ctrl+K`, which in a terminal kills to the end of the line;
The user asked for that key by name. And the matcher takes letters in order, not words, so a long
line can spell almost anything: "login" is inside "corriendo **lo**s tests han**g**ar
attent**i**o**n**". That is why a match in the title outranks one that needed the subtitle.

## Unread is two things: the inbox, and the user's own mark

**Decision:** a session counts as unread when the notification list holds something from it that
has not been read, or when `Pane::marked_unread` is set. The mark is his, is written to
`config.json` beside the session, and is cleared by opening the session or by marking it read.

The inbox cannot carry the mark on its own. It only records two transitions, a session starting
to ask and one finishing off screen, so a session that never notified has nothing to flip; and
it dies with the process, while "I have not dealt with this one" is worth keeping over a
restart, the same way pausing is. Using the pane for it also means the bell keeps counting
notifications only, which is what the bell is about.

Start-up applies the marks *after* the first session is selected, because selecting one reads
it, and Hangar opening the top card is not the user reading it.

## The sidebar filters are alternatives, not conditions

**Decision:** the state toggles and `sin leer` form one group of alternatives. A session is kept
when it matches any toggle that is on, and with none on nothing is hidden.

A view of *te necesita* and *trabajando* leaves out the session that finished while the user was
looking elsewhere, and adding *listo* brings back every session he already read. What he wants in
that view is the unread ones, so the filter needed a criterion that is not a state, joined to the
states with "or" rather than "and". `sin leer` on its own is then a useful view by itself: the
sessions with something in the notification list he has not opened. The bell in the header counts
the same notifications, and opening a session reads them, so the filter empties itself as he works
through it.

Unread lives in the notification list, which only exists while Hangar runs and only records a
session starting to ask and one finishing off screen. A restart therefore starts with nothing
unread. Persisting it would mean writing a file per notification, and the filter answers a
question about this sitting, not about last week.

## Launch through an interactive bash

**Decision:** panes run `bash -i -c "<command>; exec bash -i"`. The user's `claude` is a
bash function in `~/.bashrc` that chooses an account and runs Claude at lower CPU priority;
only an interactive shell loads it. Hangar answers nothing for it: a pane shows the same
account prompt as any terminal, because picking the account per session is the point of it.

## The file tree and the file contents live in different panes

Sharing one pane meant the tree could never be expanded past a few folders without losing
the file being read. The tree now owns its pane whole and everything readable opens in the
tab strip beside it, which is also where the terminals are. One place for "what I am looking
at", one place for "where things are".

## No language server

An LSP client per language would answer better than `symbols.rs` does: real scopes, types,
references, rename. It also means a server process per language per worktree, an install
step for each, and a protocol to speak. For a window whose job is to run agents, reading the
files once and remembering what they declare answers the question that actually comes up,
costs nothing to install and is wrong only in the case where two files declare the same name,
where it says so instead of guessing.

## Ctrl+W and Ctrl+T stay with the agent

Both are keys Claude Code uses: `Ctrl+W` deletes the word behind the cursor and `Ctrl+T`
shows its todo list. Hangar closes a tab with `Ctrl+W` only when the tab on screen is not a
terminal, and has no shortcut at all for another terminal: that is the `+` on the strip and
"Abrir terminal acá" in the tree's menu. A runner that eats its agent's keys is worse than a
runner with fewer shortcuts.

## `rg` may be a shell function

`rg` on this machine is a shell function that delegates elsewhere, so `Command::new("rg")`
fails even though `rg --version` works in a terminal. `search.rs` looks for an executable
file named `rg` on `PATH` and falls back to `git grep --untracked`, which every Hangar
worktree has by definition and which prints the same `path:line:column:text` shape.

## A bulk close asks about agents; a single close does not

Right-clicking a tab offers its card's menu and, after it, closing the tab, the others, the
ones to its right, or all of them. The closing entries go last because Enter runs the first one.
Only the bulk answers ask, with three buttons: cancel, close only the views, or close
everything including the named agents. Closing one tab is the tab that was clicked, so it
needs no ceremony and matches its own ×. Closing "all" is the one that can end a Claude Code
nobody meant to end.
## A patch is cut, not shown whole

A diff pane will show at most 5000 lines or 1 MB of a patch and says in the pane how much it
left out. The alternative was showing everything, which is what froze the window: "Archivo
completo" asks git for `-U100000` context, so one 20k-line file is a 20k-line patch, and the
source view highlights and lays out every line of it before the window draws again. Reading
past 5000 lines of a diff is not what the pane is for; a file that long is read in the editor
tab. A cut patch also loads with the syntax highlighting off, since the regex pass over the
text is the very cost the cut exists to avoid.

## The caller says whether a file is untracked

`vcs::branch_patch` used to run `git ls-files --others --exclude-standard` itself to decide
whether the path it was given has a diff at all. That walks the whole worktree, and the pane
asking for the patch had just read the same answer into its file list, so opening the "Rama"
tab paid for the walk twice. The status is a parameter now. A file opened with no list beside
it asks `vcs::is_untracked`, which gives git the one path, so git stops there.

## The commit list hides rows instead of rebuilding them

Each commit row is seven widgets with a click handler, and the filter box rebuilt all 200 of
them on every keystroke. The rows are built once per history now and filtering only sets each
one visible or not, which a `Box` skips when it measures. A `ListView` would have virtualized
the rows as well, and it is the right answer if the list ever shows thousands; for 200 rows it
would have changed the click and selection behaviour and the `hangar-commit` styling for a
cost that is already paid once.

## A file is read on a worker thread, like everything else slow

Opening a file used to call `files::readable` straight from the click handler: a `metadata`,
a full read of up to 2 MB, a zero-byte scan and a UTF-8 validation, then `set_text` and
`guess_language`, all before the window could draw again. That is the freeze people saw when
they clicked a file. `Editor::load` now reads on the GIO pool and applies the text in the
continuation, with the view not editable until it lands, so `save` cannot write an empty
buffer over the file. A jump asked for before the text arrives is remembered and done after.

## The tree caches each directory and moves the selection in place

`rebuild()` destroyed every row and re-read every expanded folder from disk, and it ran on
expand, collapse, right click and plain file clicks. Ten expanded folders meant ten blocking
directory reads to move one highlight. Each directory's entries are cached now, read in the
background on a miss, and dropped only when `reload()` runs, which is what every create,
rename, delete and duplicate already calls. Selecting a row swaps the `active` class on the
two buttons involved instead of rebuilding, so a click costs two CSS changes.

## Folder marks come from a map of ancestors

A folder row carries the mark of what changed inside it, which it found by scanning the whole
change map with `starts_with`: 300 rows against 200 changed files is 60000 path comparisons
per rebuild. When git status lands, every changed path's ancestors are walked once into a map
keyed by path, so a row is one hash lookup. A folder takes the change of the lowest changed
path under it, in sorted order, rather than whichever one the map happened to yield first, so
its letter no longer moves between rebuilds.

## The whole-file search waits for the typing to stop, and caps rows per file

The needle box had `GtkSearchEntry`'s own delay but the include box had none, so typing `*.rs`
started four ripgrep runs over the worktree; clicking a file header to fold it started another
one just to turn an arrow around. Every run is debounced by 200 ms now, and folding or
revealing a group redraws from the hits already in hand. The result list also builds at most
20 rows per file, with a row that reveals the rest of that file, because 2000 hits meant
around 9000 widgets realized in one main-thread pass.

## The editor stops paying for highlighting it cannot use

The gutter drew line marks although nothing ever adds one, and the undo stack had no limit, so
it grew for the tab's whole life; the marks are gone and the stack holds 500 steps. Syntax
highlighting is off above 512 KB and the find bar's highlight-all and match count are off
above 256 KB, both of which scan the whole buffer: a 1.9 MB minified file is one line the
highlighter re-parses on every draw. With the count off, the find bar says
"archivo grande: sin conteo" rather than showing a number it did not compute.

## The phone client is served by Hangar and carried by Tailscale, not hosted anywhere

The page could have been published to a host like Railway and talked to this machine over the
internet. It is served by the binary instead, from `127.0.0.1`, and reaching it takes Tailscale.
Three reasons. A page served over HTTPS cannot call a plain HTTP address, so a hosted page would
have forced a public certificate and a public name for the laptop anyway. The endpoint that
answers a session types into a terminal on this machine, which is not something to put behind a
login on the internet. And shipping the page inside the binary means there is no deploy and no
second version to keep in step: rebuilding Hangar ships the page.

What it costs is that the laptop has to be awake, and that the phone needs Tailscale installed
once. Both were acceptable; the agents and the conversations are on the laptop either way.

## A hand-written HTTP server instead of a web framework

`src/phone.rs` parses the request line, the headers and a `Content-Length` body with `std`, and
nothing else. A framework would have brought an async runtime into a process whose whole design
is one thread owning the state, for a server that answers one phone with four routes. The
routing is a function from a request to a reply, so every route, the token check included, is
unit tested without opening a socket.

## What needs the user's attention is a question, not a fifth state

The sidebar filtered by the agent's reported state: `te necesita`, `trabajando`, `listo`,
`en pausa`, plus `sin leer` as an alternative. That combination cannot express the list he
actually wants, because two different situations both report `listo`. A session that finished
and is waiting for his answer is `listo`, and so is the one he already answered. A session
restored from the config that nobody has opened is `listo` too: `decide` sees no agent, a
silence as old as the process and no bell, so it falls through to `Done`. After a restart every
saved session reads `listo`, which is why a filter of `trabajando`, `te necesita` and `sin leer`
showed none of them.

Adding a fifth state would have fixed the sleeping half and left the rest: "finished and
unanswered" is not a state the agent can report, because it depends on whether the user has typed
since. So attention is a predicate over a candidate instead, `view::waiting_for`, returning why
a session waits: it asked, it finished and nobody answered, something is unread, it says it is
working but nothing has moved for ten minutes, or it is restored work nobody opened. A paused
session never waits, and neither does one that finished and already got an answer, which
`typed_ms` against `activity_ms` tells apart.

Attention mode replaces the state toggles rather than stacking on them, and carries its own
order, because a sort by title or by project would undo the one thing it is for. The phone gets
the answer computed here rather than deriving it again in the page, so the chip and the sidebar
cannot drift apart.

Built that way the mode held nine of twelve sessions, which is not a list of what he is working
on. The user asked for the narrower question: what is happening now, plus what was said recently.
So membership is `in_hand`: working or asking whatever its age, or anything said in the last two
hours, and never paused. `waiting_for` stays, but only to label a card with why it is there.

The recency cannot come from the pane's own clock. `last_activity_ms` is the terminal's, and a
restart resets it, so right after one every session claims it moved three minutes ago, which is
exactly what the twelve rows showed. The transcript's modification time is the honest answer:
Claude Code appends to it every time the user sends something and every time the agent answers, and
it survives a restart. Resolving that path can mean listing a profile's project folders, so each
pane resolves it once and keeps it, then stats it on the tick. The same reading now fills the
age in the corner of every card, which was the lie that started this.

## The conversation panel is GTK, not a webview

**Problem:** reading a session in the terminal costs more than it should. A long answer
scrolls past, a tool's output is a wall of text, a table is ASCII and an image is a path.
The user wants to read a session as a conversation, with the terminal one tab away, and the
phone page already does exactly that in HTML.

**Decision:** build the panel from GTK widgets and keep the page for the phone. The window
already owns every piece: `chat.rs` turns the transcript into turns and imports no GTK,
`SourceView` and `theme.rs` colour code, the hover card exists, and the strip is already per
session, so a conversation is one more `TabKind` beside `Terminal { pane }` and the terminal
keeps running behind it.

**Not chosen:** `libwebkitgtk-6.0` with the page inside it. It would have shipped the reading
side in a day, but it puts a browser engine in the process that holds his agents, needs a
package that is not installed on this machine, and the page is laid out for a phone.

**Would change if:** the panel has to render something only a browser can, such as Mermaid.

## A tool's answer is clipped before it travels

**Problem:** a turn now carries what the agent thought and what each tool answered, and a
tool answer can be a whole file. The phone asks for the turns on every poll.

**Decision:** `chat.rs` clips each of them, 2,000 characters for a thought, 800 for a call's
arguments, 1,200 for its answer, and marks what it cut with `…`. What is read is what a
conversation can hold; the file itself is one tab away.

**Would change if:** the panel grows a way to ask for one step in full, which is the honest
fix and the reason the clip lives in one place.

## A conversation is read from the end of the file

**Problem:** `chat::read` read the whole transcript and parsed every line to keep the last few
turns. Measured on this machine: a 54 MB transcript cost 0.10 s and 80 MB of memory per read,
for the last turn alone, and the phone asks for it on every poll. The largest transcript here
is 180 MB. A panel on the 500 ms tick would have paid that twice a second.

**Decision:** read the last two megabytes, drop the half line the cut lands on, and parse that.
A window that does not hold the turns asked for is widened four times over, up to 32 MB, so a
transcript of enormous lines still answers. Same reading, 0.01 s and 29 MB.

**Not chosen:** remembering a byte offset per session and reading only what was appended. It is
faster still, but it needs state the two callers do not have, and the window already costs
nothing.

**Would change if:** a client asks for the whole conversation rather than the last turns.

## The hover card reads the conversation, not the screen

**Problem:** the card over a session showed the last eight lines of its terminal. For an agent
at work those lines are tool output, a spinner and whatever tip Claude Code printed, which say
nothing about what it is doing and are not worth the width they take.

**Decision:** a session that is asking for him keeps showing its screen, because the question it
waits on is drawn there and never reaches the transcript. Every other session shows the opening
of the last message instead, read from the transcript and drawn by the conversation pane's own
renderer. The card also grew a box that types an answer into the session, so a short reply does
not cost opening it.

**Not chosen:** showing both at once. The card is 420 px wide and already carries the title, the
branch, the age, the folder and the links; a second block of text would make it a window.

**Would change if:** a session's state stops being a reliable way to tell "waiting on you" from
"working", which is what decides between the two.

## Dictation runs on this machine, in batches

**Problem:** the phone page dictates because the browser hands it `SpeechRecognition`. The
desktop has nothing like it, and nothing on this machine turned speech into text.

**Decision:** install `whisper.cpp` with the multilingual `small` model under the data folder and
record with `pw-record`, which PipeWire already provides. The microphone records until it is
clicked again, then the words land in the box. Measured: 11 seconds of speech read in 3.4
seconds, with nothing leaving the machine and the recording deleted once it is text.

**Not chosen:** a streaming engine such as Vosk, which would show words as they are said. It is
worse at Spanish, and dictation here is for writing a message rather than for live captions. Nor
a cloud API: a conversation with an agent is the last thing worth uploading.

**Would change if:** waiting for the whole sentence to be read starts to annoy, which would mean
a streaming engine for the interim words with this one correcting them at the end.

## The session list orders by a coarse clock, not by the last line

**Problem:** The user: "las sesiones en el sidebar cada segundo se pasan moviendo de abajo hasta
arriba es molesto". Attention mode ordered by how long ago something was last said, read from the
transcript's modification time. Claude Code writes that file on every message and every tool
call, so each line an agent produced lifted its card over the others. Measured on a simulated
hour of three agents working at 7, 11 and 13 second rhythms: 915 reorders, about one every four
seconds, each one a card walking out from under the pointer.

**Decision:** two layers. The age that decides the order is rounded down to five-minute steps
(`view::RECENCY_STEP_MS`), so every session that spoke in the last five minutes is equal and
keeps the order it was opened in; the same simulated hour now reorders zero times. On top of
that, the list is never rebuilt while the pointer is inside it: the order a tick worked out is
applied when the pointer leaves. Within that, the order is three groups by state, te necesita,
trabajando and listo, with the last thing said deciding inside each one, and the window the mode
keeps is eight hours of having said something. It was first built with "waiting for an answer"
as the top group, which put a session that finished and had not been answered above everything
that was working: "ahorita escribo o contesto y el trabajando se va hasta abajo". The group is
the state and nothing else.

**Not chosen:** remembering the order last drawn and only moving a card when its rank changes by
more than some margin. It keeps the list calmer still, but the order stops being a function of
the sessions, which is what makes it testable without a window; and the first draw after a
restart would have no order to be calm about.

**Would change if:** five minutes turns out to be the wrong coarseness. It is one constant, and
the test that counts reorders over a simulated hour is what should decide the next value.

## A new order arrives as a crossfade, and never on top of what he is reading

**Problem:** The user, after the order itself was fixed: "arreglaste tambien el bug que los popovers
o tooltips a veces se esconden se quitan etc etc?" and "agreguemos animaciones al momento de que
se van reordenando". Two defects with one cause. `rebuild_sidebar` destroys every card, and it
starts by closing the hover card because a popover outliving its parent warns; so any rebuild
took the card off the screen, including while he was reading it or typing an answer into it.
`expire_hover_card` already refused to close a card he was writing in, and the rebuild went
around it. The tooltips were the other half: GTK re-queries a tooltip every time it is set, even
with the same words, and the bell, the attention row and the cards all set theirs twice a second,
which takes a tooltip that is showing off the screen.

**Decision:** `refresh` holds the rebuild while the pointer is in the list or a hover card is
open, and `set_tooltip` writes only when the words changed. The cards are then built into a new
page of a `GtkStack` and crossfaded in over 220 ms, with the old page removed once the fade is
over.

**Not chosen:** animating each card from its old position to its new one. GTK4 can do it, with a
layout manager of our own and a tick callback per card, and it is the thing that would read best;
it is also a subclass and a frame loop for a list that now reorders a few times an hour.

**Would change if:** the crossfade reads as a flicker rather than as movement. The duration is one
constant, `REORDER_MS`.

## The hover card belongs to the sidebar, and its timer belongs to one session

**Problem:** The user: "cuando me muevo de pane a pane el hover se bugea bien raro". Three defects,
one shape. Every card arms a 450 ms timer when the pointer enters it and the timer asked a single
`hover_on_card` flag whether the pointer was still on a card: running the pointer down the list
left a queue of timers, each of which found the flag set by whatever card the pointer had reached
and opened **its own** session's card, beside a row he had already left. `hide_hover_card_soon`
had the mirror of it: leaving a card scheduled a close that only asked whether the pointer was
inside the popover, so coming back out of the popover onto its own row closed the card and the
enter timer opened it again half a second later. And the card hung off the row, which every
rebuild of the list destroys.

**Decision:** `hover_card` holds the id of the session the pointer is on instead of a flag; the
timer opens a card only when that id is still its own, and a leave clears it only when it is
still its own, because GTK can deliver the next card's enter first. The closing timer asks the
same question. The popover is parented to the sidebar, which outlives every rebuild, and told
where to point with `compute_point` from the row; `rebuild_sidebar` no longer has to close it,
and the rebuild guard in `refresh` is back to the pointer being in the list or in the card.

**Not chosen:** one timer owned by the window, rearmed on each enter. It is less code, and it
also means the card of the row he stopped on opens at a moment decided by the row he passed over.

**Would change if:** the card pointing at a place rather than at a row becomes a problem. It
follows its row on every tick, which is what a list that scrolls or is rebuilt underneath needs.

## Nothing that blocks the hover card is remembered in a flag

**Problem:** The user, still: "a veces hago hover y no funciona el popover no se muestra ni nada".
Not the same defect as the one above, which flashed the wrong card; this one shows nothing at
all, and from then on. Three causes, all of them a piece of state that outlived what it
described. `hover_blocked` was set when a menu opened and cleared when it reported closing, and
a menu parented to a row that the next rebuild destroyed never reported closing, so the flag
stayed set and no hover card opened again for the life of the process. The rebuild also replaced
the row under the pointer, and GTK sends no `enter` to a widget the pointer did not move onto,
so the new row armed no timer. And the card closing on any movement of the scroll adjustment,
added the same day, closed it during the crossfade, which moves that adjustment on its own.

**Decision:** `hover_blocked` is a question asked of the three popovers (`is_visible`), not a
flag. The right-click menu hangs off the sidebar like the hover card, and both are pointed at
their row by `point_at`, which runs on every tick while a card is open, so the card follows its
row instead of closing. The rebuild guard counts the pointer being on a row, because the card's
own surface takes the crossing event away from the list and the list would otherwise be rebuilt
under a pointer that never moved.

**Not chosen:** a timeout that clears the block. It hides the defect instead of removing it, and
the window already holds the popovers it would be guessing about.

**Would change if:** parking the pointer on the list and walking away becomes annoying, since
nothing reorders or appears while it is there. Everything a card can be told without being
rebuilt, which is the state light, the title, the age and the unread mark, still updates.

## An agent asks to close its session; only he can close it

**Superseded** by "An agent closes its own session at once, and git decides whether the worktree
can go" below.

**Problem:** The user wants an agent to clean up after itself, closing its Hangar session and
deleting its worktree when the work is done, "pero nunca hacerlo solo": the agent may suggest it
or do it when told, never on its own decision.

**Decision:** `hangar close [--worktree]` only leaves a request in
`~/.local/state/hangar/close/<pane-id>`. The tick turns it into the same confirmation window the
menu's "Borrar el worktree" opens, and nothing is closed or deleted until he clicks its button.
Before showing the window Hangar counts uncommitted files and commits no remote branch has, and
shows them in red, for the menu as well as for the agent.

**Not chosen:** letting the agent run `git worktree remove` and close the pane itself. The rule
"never alone" would then live only in the agent's instructions, and an instruction can be
misread; a window he has to click cannot.

**Would change if:** the window becomes noise because he always approves. A setting to skip it
for worktrees with nothing pending would be the next step, not removing the window.

## Keeping the laptop awake with the lid closed is a switch he turns on

Agents keep working while the user walks away, but a closed lid suspends the laptop and every
session with it. Changing `HandleLidSwitch` in logind would need `sudo` and would apply always.
Instead the ☕ button asks logind for a `handle-lid-switch` inhibitor over the system bus, which a
local user may take without a password. It is never saved in the config, so it is off every time
Hangar opens, and logind drops it when the descriptor closes, so a crashed Hangar cannot leave the
lid ignored.

## A free chat is a folder of its own, not a project

**Problem:** The user wants conversations about his machine that belong to no repository, several at
once, each one kept apart: "mantener varios chats para distintas cosas".

**Decision:** each chat gets its own folder under `chats_dir` (`~/hangar-chats` by default). The
session starts there like any other, so the per-folder account launcher still picks the account,
and a closed chat reopens with `claude --continue` in its folder, which can only find that chat's
conversation. The list and the palette group these sessions under "chats". The folders are never
added to `repos`, so every git flow (worktree dialog, branches, the phone's branch tab) ignores
them without a special case.

**Not chosen:** one shared folder for every chat, which would make `--continue` pick whichever
chat spoke last; and registering chats as projects, which would put them in git dialogs and in
the rescan that runs `git` every four seconds.

**Would change if:** he wants a chat inside an existing folder, such as `~/Downloads`; that would
need a session id per chat rather than a folder per chat.

## An agent closes its own session at once, and git decides whether the worktree can go

**Problem:** the confirmation window of "An agent asks to close its session; only he can close
it" became the noise that entry predicted. The user asked for the agent to act once he approved
(spec S9 in `odd/tasks/agent-control.md`): "una vez el agente confirma que yo aprobe la accion o
yo mismo le dije cierra el chat que lo haga ya". He also wants agents to close sessions that are
no longer worth keeping, "si no hay nada pendiente" (S10).

**Decision:** `hangar close [--worktree]` acts at once and answers the agent through
`~/.local/state/hangar/close-reply/<pane-id>`. The rule that protects work moved from his click
to a check in `git::check_worktree_close`: `--worktree` is refused while the worktree has
uncommitted or untracked files or commits missing from its upstream (or from the default branch
when there is none), and the session is then not closed either, so the agent can report it.
`--force` skips the check for when he said to discard the work. The main checkout and a locked
worktree are refused always, and a worktree with submodules unless `--force`: `git worktree
remove` refuses those, and it runs after the agent has its answer, so the check asks first. The branch goes only when `git branch -d` agrees it is merged or pushed. The Claude
transcript is never deleted.

**Not chosen:** keeping the window for worktrees with pending work. An agent that hits the
refusal tells him what is left, and he answers in the conversation he is already reading; a
window would ask the same question in a second place.

**Would change if:** an agent closes a session he still wanted. The check only knows about git,
not about a conversation he meant to come back to; the transcript survives, so that case is a
resume, not a loss.

## Agents drive Hangar through files, take turns on the screen, and see one account

**Problem:** The user wants a session to start, find, show, read and type into other sessions
("que claude pueda controlar todo hangar por el chat"), several agents at once without
fighting over the screen ("que esperen su turno"), and his two Claude accounts, which belong to
separate organisations, kept apart ("sin que las cuentas de claude sepan de la otra").

**Decision:** the `hangar` binary gets `sessions`, `show`, `next`, `read`, `send` and `new`,
which talk to the window through request and reply files in `~/.local/state/hangar/control/`,
the channel `hangar shot` already used. Screen changes wait in a first-come queue with an 8
second minimum hold, and the user's clicks push every agent back 15 seconds. A command run by an
agent filters every list and lookup to sessions whose `claude` process runs with the same
`CLAUDE_CONFIG_DIR`, falling back to the account Hangar recorded and then to the wrapper's own
folder rules for a sleeping session. The caller is the `claude` process found above the command
in the process tree, never `HANGAR_PANE_ID` or `CLAUDE_CONFIG_DIR` as the command line sets them,
and the window checks the caller's account again before it acts. Each account keeps its free
chats in its own folder (`~/hangar-chats`, `~/hangar-chats-<profile>`). From the user's L6:
isolation is the tool's job alone, so no prompt or profile text mentions it and no command
output says other sessions exist or were hidden.

**Not chosen:** a Unix socket server in the window. It answers faster, but it is a second
listener to keep alive and secure, and half a second is fast enough for a command an agent
runs. Trusting `HANGAR_PANE_ID` to tell an agent from the user was not chosen: a command with
`env -u HANGAR_PANE_ID` would have seen everything. The snapshot the window writes is readable
by the same user anyway, so the filter is a guard against stumbling onto the other
organisation's work, not a security boundary.

**Would change if:** an agent needs to follow a session live, which polling files does badly,
or the accounts start running as different Unix users, which would make a real boundary
possible.

## A session started for an agent is told its account, and its prompt waits for the input box

**Problem:** `hangar new --chat "Videos demo con Playwright" --background --prompt "..."` typed
the whole prompt into the account wrapper's `Account?` question, which answered `Unknown
profile` and left a bash prompt. The tick looked for the question on the cursor line, but
`Pane::cursor_line` asked VTE for a range that starts and ends on one row with `-1` as the
last column, and VTE 0.84 returns an empty string for that, so the question was never seen in
any pane. Twenty-five seconds later a fallback typed the prompt blind. After that, Claude Code's
folder trust dialog ignored the `1` typed into it, because it disables digit keys and starts
on "No, exit".

**Decision:** three changes. The cursor line is read up to the start of the next row, which
also fixes the phone's view of a session stopped on the question. A session Hangar starts for
an agent, or wakes with a recorded account, starts with that account chosen (`accounts::Pin`):
a `claude` function for that one command runs the real binary with the account's config
folder, the same thing the wrapper runs after its question, so the question never appears.
The prompt is typed only when Claude Code's input box is on screen, or its hook reported with
no question or dialog showing, and never on a timer; a session that is never ready gets
nothing and a log line. The trust dialog is answered with the down arrow and Enter, one key
per redraw, for sessions an agent opened and for free chats Hangar has just created.

**Not chosen:** answering the question from the screen, now that the screen can be read. It
works until the wrapper's wording or timing changes, and the failure mode is a prompt sent to
the wrong place; not asking cannot fail that way. Writing the folder into Claude Code's trust
list in `~/.claude.json` was not chosen either: that file belongs to Claude Code and to each
account, and Hangar does not write Claude's config.

**Would change if:** Claude Code gains a flag or setting to trust a folder at launch, or the
wrapper accepts an account by environment variable, which would replace the function.

## Hangar trusts only the folders it made

**Problem:** a worktree made with "Nuevo worktree" (`wt-1202-1455` of webapp) opened on Claude
Code's folder trust dialog, and an Enter picked "No, exit", its first option. Claude Code had
renamed the trusting option to "Yes, I trust this folder and its repository", which the
exact-match check missed, and nothing followed a session the window opened in a new worktree,
so Hangar neither answered the dialog nor knew to keep keys away from it. The `|| claude`
fallback of the start command then drew the dialog a second time.

**Decision:** the dialog is any "No" option beside one that starts with "Yes, I trust this
folder", and while it is on screen Hangar types nothing, whatever the hook reported. Hangar
answers it on its own only in folders it made itself (`control::made_by_hangar`): a worktree
git registered for a repository in `repos`, right under `<workspaces_dir>/<repo name>`, and a
free chat right under any account's chats folder. A folder an agent made inside one of those,
or a plain folder beside the worktrees, does not count.
That holds whoever starts the session: `hangar new --dir` from an agent no longer passes the
dialog in a folder Hangar did not make, so an agent steered by text it read cannot make Claude
Code trust a repository whose settings run commands. Its prompt waits in the follow, which
does not give up while the dialog waits for the user, and goes in once he has answered; it is
dropped when he picks "No" or the terminal ends. Text queued for a running session never
presses a key, and the dialog counts only as the bottom of the screen, so a tool's output
that quotes it above a permission prompt does not get an Enter.
Claude Code now says that trusting a worktree trusts its whole repository, including what is
added there later; that is accepted, because Hangar only makes worktrees of repositories the user
added to it, which he already works in.

**Not chosen:** answering the dialog in every folder. The dialog is Claude Code's guard against
a repository whose `.claude/settings.json` runs commands or pre-approves tools; a folder the user
opens from elsewhere keeps the question, and he answers it.

**Would change if:** Claude Code gains a flag to trust a folder at launch. This replaces the
part of the entry on the account question that let every session an agent opened pass the
dialog.

## The live preview lends the session's own terminal

**Problem:** hovering a card showed a text summary of the session, which was often a badly
wrapped piece of the screen, and it opened over the whole card. The user wanted to see a running
session's terminal as it is, scroll it and type into it, without switching to it.

**Decision:** the preview opens only from the card's status line and, for a running session,
holds that session's own `vte4::Terminal`. Opening it takes the terminal out of its scrolled
window, which stays in the tab stack as an empty page, and puts it into a scrolled window in
the popover; closing it puts it back. VTE keeps the screen, the scrollback and the pty in the
terminal object, not in the widget's surface, so moving it loses nothing. The one visible
effect is size: the agent sees a window resize when the preview opens and another when it
closes, and Claude Code redraws for each. An `Esc` typed into the preview closes it and is not
passed on, because the same key would interrupt that agent.

**Not chosen:** moving the whole scrolled window, which is a `gtk::Stack` page, so taking it
out would drop the page and its tab. A second terminal on the same pty is not something VTE
offers: a `vte4::Pty` belongs to one terminal, and two readers would split its output. Copying
the screen into a label, which is what the text card did, cannot be typed into or scrolled.

**Would change if:** resizing the agent on every peek turns out to disturb it, for example
by reflowing a long output it is in the middle of. A preview the size of the main area would
remove the resize at the cost of covering the session on screen.

## A session's links are read from its transcript and saved in the config

**Problem:** The user wants to paste a pull request, a Jira or Linear ticket or a Claude artifact
into `Ctrl+K` and land on the session that worked on it, sleeping sessions included, and a
session can hold several of each. The branch only names one pull request and its ticket keys.

**Decision:** the links come from the session's Claude transcript, where the agent's own
messages and tool results already carry them, plus `hangar link` for an agent to attach one
explicitly. Every 5 s a worker thread reads, for each session whose transcript moved, only the
complete lines past the byte offset of the last read; transcripts reach hundreds of megabytes,
so rereading them would cost seconds each time. The links and the offset are saved with the
session in `config.json` (`PaneRecord::links`), so a restart neither forgets a sleeping
session's links nor reads its transcript again from the start. Each source keeps at most 200
links, newest kept, because a transcript that lists hundreds of pull requests is a pasted
search result rather than the session's own work.

**Not chosen:** a separate state file. The links belong to the session and should disappear
with it, which the pane record does on its own. Re-reading every transcript at start-up was
not chosen either: twenty-five transcripts can add up to gigabytes.

**Would change if:** the config grows large enough that saving it on each new link is felt,
which would move the links to their own file under the state folder.


## The new client is drawn with iced, not gpui

**Problem:** `hangar-next`, the GPU client of the daemon (`docs/daemon.md`), should look like Zed,
and Zed's own UI framework is gpui (`gpui` 0.2.2 on crates.io). This repository builds on Windows
with the MSYS2 GNU toolchain (`x86_64-pc-windows-gnu`, cargo 1.100), while Zed only supports the
MSVC toolchain there.

**Evidence:** a spike window with one line of text, `cargo build --release` of `gpui = "0.2.2"` on
this machine, stopped in gpui's build script after 423 crates: `panicked at gpui-0.2.2/build.rs:356:
Failed to find fxc.exe`. gpui's Windows renderer is DirectX 11, and a release build compiles its HLSL
shaders with `fxc.exe` from the Windows SDK, which is not installed here (only `NETFXSDK` is under
`Windows Kits`) and needs an administrator install of the SDK. Debug builds skip that step, but the
binary the user runs is a release build. gpui was also Hangar's first toolkit and was left for missing
terminal features (see "GTK4 and VTE instead of gpui").

**Decision:** iced 0.14 with its default `wgpu` renderer (DX12 or Vulkan on Windows, Vulkan or GL on
Linux, a `tiny-skia` software fallback), plus the `canvas` feature for the terminal grid. It builds
with the GNU toolchain from crates.io alone, has no Windows-only dependency, and enables X11 and
Wayland by default, so the same crate builds on Linux. The Zed finish comes from the brand tokens
(`crates/hangar-next/brand/tokens.toml`) and bundled IBM Plex Sans and JetBrains Mono rather than
from the toolkit. The terminal grid stays `alacritty_terminal`, the same parser the daemon uses.

**Not chosen:** installing the Windows SDK to feed gpui `fxc.exe` (`GPUI_FXC_PATH`), because it
changes the build machine for one crate and Zed still does not support the GNU target; switching the
repository to MSVC, because the GTK client builds against MSYS2's GTK.

**Would change if:** gpui ships precompiled shaders or supports the GNU target, or Hangar moves to
the MSVC toolchain.

## Two rows above a conversation, and the window's search rides in the tab strip

**Problem:** at 1440x1000 a conversation had four rows above its first message, about 130 px:
the window's row (the list's buttons, "hangar / title", the Ctrl+K box, the bell and the lid
switch), the pane's tabs, the session header ("project / title" and its buttons) and the chat
header (model, context and the conversation's buttons). The title was said three times. He
said: "siento que todos los titulos de arriba los botones todo eso estorba o abarca mucho
espacio la verdad son botones utiles".

**Decision:** two rows, about 65 px (`a_conversation_has_two_rows_above_its_first_message` in
`ui_tests_chat.rs`).

- The top right pane's tab strip carries the Ctrl+K box (shortened to "Buscar Ctrl+K", the
  full description in its tooltip), the bell and the lid switch, title-bar style
  (`App::chrome_pane`). The list's buttons (☰ and panel mode) open the activity bar, and the
  strip in focus mode. The window's own row comes back only when no pane can carry them: panel
  mode, the inbox or "mientras no estabas" over the main area, no session in that pane, or no
  daemon.
- The title lives in the session's tab only. The header starts with the state and
  "project /", the title, branch and folder in that prefix's tooltip. A double click on the
  tab on screen renames, where a click on the header's title used to.
- In the conversation, the model and context chips and its buttons (up, down, search, to the
  end, pictures, rails) join the session header (`App::chat_bar`). Below 1280 px of pane
  (`panes::FULL_HEADER_WIDTH`) the session's buttons fold into "⋯" with "Plegar todo" and
  "Desplegar todo", reusing the narrow pane's fold; the Chat | Terminal switch stays.
- The chat header's "Volver a la terminal" button went: the switch's "Terminal" does the same,
  and Ctrl+Shift+H still toggles.

**Not chosen:** one row for tabs, header and chips. At the usual 1000 px pane the tabs alone
take about 600 px, so every button would hide behind "⋯".

**Would change if:** the window draws its own title bar (no system decorations); then the
search and the window buttons move into it and the strip goes back to tabs only.

## An artifact with no copy opens its claude.ai page, signed in through a profile Hangar keeps

**Problem:** an artifact published through the claude-artifacts server, or on another machine,
has no local copy, and the viewer only said "El archivo de este artifact ya no está en esta
máquina", so the user could not see it inside Hangar at all.

**Decision:** the viewer opens the claude.ai page itself in `hangar-view --url`, a WebView2 or
WebKitGTK window whose profile lives under Hangar's state folder (`webview/claude`). The user signs
in to claude.ai once in that window and the profile keeps the sign-in. The window accepts only
`https://claude.ai` addresses on its command line and follows web pages and pop-ups, which the
sign-in needs. Copies keep a profile of their own (`webview/pages`), apart from claude.ai's,
because WebView2 refuses a profile folder another window holds with other settings.

**Not chosen:** downloading the page with the user's claude.ai cookies, which would mean reading
the browser's credentials; embedding the page in the iced window, left out for the reasons in
`docs/context-ui.md` section 1; the default browser, which leaves Hangar and is still one click
away ("Abrir en claude.ai").

**Would change if:** the claude-artifacts server offers a way to fetch a page's files with a
token Hangar can hold, so every artifact has a copy.

## The composer is one row, and the footer shows only when its answer is out of view

**Problem:** at 1440x1000, between the last message and the window's status bar there were
149 px: the footer row ("📍 Estado" and "⏭️ Te necesito para", beside the background tasks'
chips such as "13 terminadas"), the box, at least 64 px tall even when empty, and a row of
buttons under it. He said: "siento que tanto lo de arriba como el input los botones de abajo
roban demasiado espacio de lectura y me siento apretado y cuesta mucho mas leer". The footer
repeats the last lines of the agent's last answer, which sit just above it whenever he reads
at the end of the conversation.

**Decision:** 68 px idle in the same window, 54% less
(`idle_the_rows_under_the_messages_take_at_least_40_percent_less_height` in
`ui_tests_composer.rs`).

- The box starts at one line and grows with the text up to its old maximum. Its buttons sit
  inside it on the same row: "/", attach (paperclip), the microphone, the drafts and the model
  (sliders) on the left, the context meter, the tall box, the keys and "Enviar" on the right.
  "Adjuntar" and "Modelo" lost their words, which live in the tooltips. Below a 560 px reading
  column (`ONE_ROW`) the box takes a line of its own over the buttons, as before.
- The footer shows only while the list is scrolled away from the end (the same distance that
  brings up "Ir al final"), when the answer that says "Te necesito para" is out of view. At the
  end the answer itself says it. The tasks' chips keep their thin row whenever there are tasks.

**Not chosen:** one thin line with the footer and the chips always on. It keeps the repeated
text and a row that costs about 26 px even when the answer is on screen. Folding the footer
into the box's row leaves the text no room beside the buttons.

**Would change if:** he loses track of what the agent waits for while reading at the end; then
the footer's "Te necesito para" comes back as a tint on the box's border rather than a row.

## Subagents get their own sidebar of cards, fed by the session's reader thread

**Problem:** a session's subagents showed only as chips under the conversation and as one line
each in "En esta conversación", with no way to tell what each was doing without opening it. He
asked for a sidebar on the right "similar a como se ven los chats a la izquierda".

**Decision:** a 300 px "Subagentes" sidebar, toggled from the session header and leader `j`,
with one card per subagent styled like a session card: state, type, name, time, newest action,
report and tool count. The session's reader thread, which already lists the subagents every
2 s, reads each subagent's transcript too, and only again once the file changed, so the window
does no reading. The open choice is kept per conversation in memory, as the media panel's and
the narrow-pane "En esta conversación" panel's are.

**Not chosen:** one reader thread per subagent, as an opened subagent gets. Ten subagents would
mean ten threads and ten file watchers for a summary line each.

**Would change if:** subagent transcripts grow large enough that rereading one on every change
costs noticeable time; then the reader keeps a byte offset per transcript and reads only what
was appended.

## Rows say what a link is from local data and `gh`, never from fetching pages

**Problem:** the "Artifacts y documentos" page and the side panels named links but said nothing
about them: "esta pagina de artifacts me voy y lo reviso y no me dice nada la verdad".

**Decision:** hangard collects, off every window's thread, what each link is about: `gh` for a
pull request's or issue's state and checks (asked again every ten minutes while open), the
document's own file for its heading and first paragraph, Jira and Linear tool results already in
the transcript for a ticket's status, and the transcript line's time for an artifact's publish.
`links.json` gains the optional fields `state`, `checks`, `published` and `updated`; an older
hangard ignores them, and `artifacts::SCAN` 4 reads every transcript again once to fill them.

**Not chosen:** asking Jira's API (no credentials on this machine) and downloading a plain
link's page for its `<title>` (it would send every address in a transcript to the network).

**Would change if:** tickets go stale because their status only shows when an agent reads the
ticket; then a per-host opt-in for Jira's API.

## The HTML page shows inside the viewer; its own window opens only on request

**Problem:** an artifact with no copy showed "El archivo de este artifact ya no está en esta
máquina" and sent the claude.ai page to a separate window, and a copy's page went to that window
too. The user: "yo queria poder leer los artifacts desde este view sin necesidad de abrirlo en otra
new tab solo si yo lo escojo o doy click abrir".

**Decision:** on Windows the viewer's body is the page itself: a WebView2 child window of
Hangar's window, laid over the body's rectangle and hidden whenever the body is not on screen or
any layer (a menu, Ctrl+K, a dialog) is drawn over the window, since a native window always draws
over iced's surface. It is built with the `hangar-view` library's builder and the same profile
folders (`webview/claude`, `webview/claude-work`, `webview/pages`), so the claude.ai sign-in is
shared with the helper window and both open a folder with the same settings. "Abrir en ventana"
is the only way to the `hangar-view` window; "Abrir en claude.ai" still opens the default
browser. On Linux the body says to use "Abrir en ventana", because wry needs GTK's loop there and
`hangar-next` never links GTK. This reverses the "embedding left for later" choice of the entry
above and of `docs/context-ui.md` section 1.

**Not chosen:** a picture of the page streamed into iced, as the browser view does, which loses
scrolling, typing and the sign-in; keeping the separate window as the default, which is what he
asked to change.

**Would change if:** an iced upgrade stops handing out the window's handle through
`iced::window::run`, or tooltips and the tab drop zones, which iced draws under the page, get in
the way; then those would need to hide the page too.

## Any tab opens in the side pane through the views panes already have

**Problem:** The user wanted to read a document or a diff beside what he is working on, as VS
Code's "split right" does with any tab: "deberia de poder ponerlas ahi en el side pane no solo
dos conversaciones de claude o sesiones de hangar al mismo tiempo". Panes could already show any
view of a session through a drag or a tab's right-click menu, but nothing visible said so, the
open document lived in the pane it opened in, and a restart brought each pane back on its
terminal.

**Decision:** a pane slot stays "a session and the view of it the pane shows"; no new kind of
pane. "Abrir al lado" (header button, `Ctrl+.` `w` `o`, `Ctrl+K`) reuses the existing split and
"Abrir en el otro panel" paths for views, and moves the viewer's host pane for the open document,
whose tab is now draggable to a pane's edge. `window.json` keeps each pane's view (omitted for
the terminal) and the document open in it, and the restore puts the session's flags back for
the pane that has the focus. Closing the pane that holds the document closes it, so it never
jumps over the pane left.

**Not chosen:** a pane that holds a free-standing document or file with no session, which would
need its own header, keys and focus rules beside the session's; one viewer per pane, because the
inline page shows one page at a time.

**Would change if:** two documents at once, or one file of the code view in each pane, are
asked for; then the viewer and the editor's open file move from the app and the session into
the pane slot.

## A long paste waits above the chat box as a chip and reaches Claude Code as one paste

**Problem:** pasting a 100 KB JSON into the chat box filled it with thousands of lines, so
his own words were lost under it, and his sent turn drew every line again in the
conversation.

**Decision:** a paste of more than 20 lines or 2,000 characters (`hangar_chat::pasted`)
does not go into the box. It waits above it as a chip named by what it holds, such as
"JSON · 4.312 líneas · 69 KB": JSON that parses, XML or HTML, a table of separated values,
a log, code, or "Texto pegado". The box shows about 13 lines before it scrolls, so 20 already
hide his words, and 2,000 characters catches minified JSON on one line. The chip and his turn's
card open the text in the code viewer from a file under `<state>/pastes`, named by a hash of
the content so opening it again reuses the file. On send, his words are typed first and each
paste goes after them as one bracketed paste with every line, which Claude Code folds in its
prompt to `[Pasted text #N]` and keeps whole in the transcript between `<pasted_content>`
tags. His turn draws such a block as a card with the same label when it is long and
structured, or when it is prose of more than 200 lines or 20,000 characters, so a long message
he typed or dictated still reads in place.

**Not chosen:** sending the paste as a file mention (`@"<state>/pastes/…"`), the way attached
files go. Claude Code loads a mentioned file through its Read tool, which reads 2,000 lines
by default, so a 4,000-line JSON would not reach the model whole in that message, and the
transcript would hold a path instead of the text. The bracketed paste is the path long
multi-line messages already take, with the longer Enter delay and the Enter retry while
`[Pasted text #N]` stays in the prompt.

**Would change if:** Claude Code starts truncating long bracketed pastes, or a paste grows past
what one terminal write carries reliably; then the file mention becomes the better route.

## The release packages use the neutral id app.hangar.Hangar, a tarball and a .deb on Linux

**Problem:** people other than the developer have to download and install Hangar on Windows,
Linux and macOS, and the existing Linux files carry the developer's name in their id
(`dev.keven.Hangar`, `dev.keven.HangarNext`). No CI job built what ships.

**Decision:** the `Release` workflow (`.github/workflows/release.yml`) builds the four product
programs on each system and packs them: the existing Windows zip from `bundle.sh`; on Linux a
tarball whose `install.sh` installs into `~/.local` without root, plus a `.deb` whose
dependencies, WebKitGTK among them, come from `dpkg-shlibdeps`; on macOS an ad hoc signed
`Hangar.app` in a disk image with an `Install.command` that adds a launchd agent. Every new
file uses one id, `app.hangar.Hangar` (the launchd label is `app.hangar.hangard`). The menu
entry and the macOS app start `hangar-open`, which asks the service manager for `hangard` before
opening the window, so the first launch works before the next login.

**Not chosen:** an AppImage. Its files live in a folder mounted anew on each run, so the
systemd unit for `hangard` would point at a path that changes, and bundling WebKitGTK into it
is fragile. A Flatpak would sandbox the terminals the agents run in.

**Migration:** the old GTK window is deprecated, so its packaging (`packaging/install.sh`,
`dev.keven.Hangar.*`, `windows/dist.sh` and the GTK-era Windows scripts) is gone, and the CI
workflows build only the product crates. The developer's own install keeps `dev.keven.HangarNext`
and `install-daemon.sh`, which now installs `hangar-cli` as `hangar` in place of the GTK window
and hides the old window's menu entry on `switch`. The new `install.sh` uses its own folder, `~/.local/lib/hangar`, and keeps any
`~/.local/bin` link or `hangard.service` it did not write, so it cannot replace that install.
Moving to the new files later means `install-daemon.sh rollback`, removing the `dev.keven.*`
desktop entries and icons, and running the new installer.

**Would change if:** signing certificates arrive (the workflow marks the steps and secret
names), or users ask for an architecture other than x86_64 on Windows and Linux and arm64 on
macOS.

## The GTK window is removed; hangar-next is the app

**Problem:** two windows lived in one workspace. The GTK window (the root `hangar` package, GTK4,
VTE and GtkSourceView) ran its sessions in-process or as a daemon client, and `hangar-next` drew
the daemon's sessions on the GPU. Every change to shared behavior had to be made and checked
twice, the GTK libraries were a build requirement on Linux and Windows, and the owner no longer
used the GTK window: "la version vieja de hangar esta deprecada la verdad ya no nos sirve, la
version nueva es la que debemos de usar".

**Decision:** delete the root package and `src/`. The repository root is a pure workspace;
`hangard` owns every session, `hangar-next` is the window and `crates/hangar-cli` builds the
`hangar` command. Nothing in `crates/` depended on `src/`: the phone server and the agent-command
files were already served by `hangard`, and `hangar-cli` already held every command the GTK
binary forwarded to it. The entries above that describe the GTK window stay as history.

**Not chosen:** keeping the GTK window as a fallback. Nobody ran it, so it would rot unchecked
while still costing build time and the GTK dependencies.

**Would change if:** the GPU window proves unusable on some machine where only a toolkit window
works; it would come back from git history, not be maintained beside the new one.

## A session opens as its conversation once Hangar knows enough to decide

**Problem:** a Claude Code session opened as its conversation only when the config and the
session's conversation id were both known the first time it was on screen. The config reaches
the window in a daemon event, so a session focused before it stayed in its terminal for the
whole run, and a session whose id came later through the hook never switched.

**Decision:** the first view of a session is decided once, and only when the answer is known.
His own choice decides first: a view saved in `modes.json`, a session the daemon kept as
chatting, or any mode he picked this run. Then a session whose conversation Hangar cannot read
(today anything that is not Claude Code, `can_chat` in `app/modes.rs`) keeps its terminal.
Otherwise, while the config or the conversation id is still missing, nothing is decided and the
window asks again after the next message; once both are there, `"chat": {"default_view"}`
picks the view (`"chat"` by default, `"terminal"` or the older `"terminal_first": true` for the
terminal). A transcript that holds no message yet shows "Esperando el primer mensaje…".

**Not chosen:** reading the config from disk at start to decide at once. The daemon owns the
config, and another client may have changed it; waiting for its event costs a fraction of a
second, during which the session shows its terminal.

**Would change if:** another agent's conversation becomes readable; `can_chat` then reads the
agent's capabilities instead of the agent's name.

## Installers and hooks touch only what Hangar owns, by full path

**Problem:** an audit of the install path found several ways an installed Hangar could run or
delete something it did not own. The session-name hook called `hangar` by name from the user's
project folder, where Windows looks first, so a `hangar.exe` committed to a repository would
run on every prompt. The Linux and macOS packages did not ship that hook's script, yet
`hangar hooks install` added `hangar-session-name || true` everywhere, so any program with
that name on `PATH` ran on every prompt. `hangar hooks install` rewrote `settings.json`, which
can hold API keys in `env`, in place and with default permissions, and left one more copy of it
per run. The Windows uninstaller ran `rmdir /s /q` on whatever `-Prefix` named, the macOS
uninstaller removed any `Hangar.app` in `/Applications`, and the macOS installer built its
launchd plist with `sed` from `$HOME`. Releases had no checksums, and tag builds restored a
build cache any branch's run could write.

**Decision:**

- The hook script runs the `hangar` installed beside it, else the first one in a `PATH` folder
  written as a full path; empty, `.` and relative entries are skipped. On Windows it runs only
  `hangar.exe`, never a `.cmd`, which would pass the name through cmd.exe.
- Every package ships `hangar-session-name` beside `hangar` (in `Contents/Resources` on
  macOS, where codesign accepts only programs in `MacOS`). `hangar hooks install` writes the
  hook with that script's full path, single-quoted for the shell, replaces an older entry that
  named it some other way, and adds no session-name hook when the script is not installed.
- `settings.json` is written to a temporary file in its folder and renamed over the old one,
  with the old file's permissions (owner-only for a new one); the backup gets the same
  permissions, and only the newest 3 `settings.json.bak-hangar-*` copies are kept. A linked
  settings file stays a link and its target changes.
- `install.ps1` lists what it copies in `hangar-files.txt`; `uninstall.ps1` deletes those
  files, then the folders they leave empty. An install older than the list gets the fixed set
  of files every zip has.
- `Install.command` records the app it installed in `~/.local/state/hangar/macos-app` and fills
  the plist with `plutil -replace`, the daemon's path single-quoted for zsh. `Uninstall.command`
  removes that app, or one of the two default places, only when its bundle id is
  `app.hangar.Hangar`.
- The `Release` workflow publishes `SHA256SUMS`, skips `Swatinem/rust-cache` for tags, and
  builds Linux and macOS with a pinned Rust (`RUST_VERSION`).

**Not chosen:** pinning the Windows Rust. MSYS2's packages cannot be held at a version, so the
job prints the version it used instead. Signing the checksums is left for when the repository
has a signing key; until then they catch a damaged or swapped download, not a release published
by someone with write access.

**Would change if:** Hangar moves the Windows build to rustup, which can pin the toolchain, or
the packages get signed, which makes the checksums a second check rather than the only one.

## Text an agent wrote never gets more power than the agent had

**Problem:** an audit of the phone page, the artifact copies and the terminal found places where
text from an agent's session could do more than the agent itself: a message with a quote in a
link broke out of an `href` in the phone page, which keeps the phone token in `localStorage`; a
transcript could name `~/.ssh/id_rsa` or a `C:\...` served path and have hangard copy it where a
webview with network access reads it; OSC 52 replaced the clipboard silently; and a dropped file
named `$(…)` ran when typed into a shell. The phone server also started by default, wrote its
token to a world-readable file on Unix and compared it with `!=`.

**Decision:** escape every value put into the phone page's HTML and serve the page with a
per-load nonce and a Content-Security-Policy; turn the phone server off unless the config turns it
on, write `config.json` as `0600` on Unix and compare the token in constant time; clean artifact
paths the same way everywhere and never copy secret-looking files; give local artifact pages
`connect-src 'self'`; ignore OSC 52 unless `terminal.allow_clipboard_write` is set; quote typed
paths for the shell that reads them. `docs/security.md` has the threat model and the full list.

**Not chosen:** moving the phone page's script into its own file for a `script-src 'self'`
policy. A nonce gives the same protection and keeps the page one file, as `docs/phone.md`
describes it. A strict `script-src` on local artifact pages was not chosen either: charts and
fonts load from CDNs, so only where a page may send data is restricted.

**Would change if:** the phone page needs a second script, or artifacts stop loading from CDNs;
then the stricter policies become possible.

## Who runs a `hangar` command is read from the process tree and the pane, not from the request

**Problem:** a command an agent runs must only see the sessions of the agent's own account.
Hangar recognized an agent only by a `claude` process above the command or `CLAUDECODE=1`, so
Codex, Gemini or OpenCode (often running as `node`) were treated as the owner and saw every
account's sessions. The daemon also took the account a request said it had, so a request
written by hand could claim to be the owner.

**Decision:** the command line walks up from itself to the topmost Hangar host (`hangard`,
`hangar-next`, `hangar`); the process right below that host is the pane's own shell, and its
`HANGAR_PANE_ID` names the pane. A `claude` above the command still decides as before. Any
other program that is not a shell between the command and the pane's shell makes the command
that pane's agent, with the account Hangar recorded for the pane, else its folder's. The pane
comes from the shell the host started, so a variable an agent sets for its children cannot
name another pane, and a copy of a host's program started inside the pane is one more program,
not the host. A command typed into a pane's shell is the owner's, as before. A command whose
walk reaches no host but that inherited `HANGAR_PANE_ID` was started inside that pane and then
cut off from it (`setsid`, `nohup` after its shell ended, `cmd /c start`), so it is that pane's
agent rather than the owner. The daemon then
ignores the account a request carries when the request comes from a pane whose agent is still
running, meaning some process in the pane's terminal is neither a shell nor `hangar`, and uses
that pane's account. Once the agent exits, the shell left behind is the owner's again. Request ids and pane ids that name files must be letters,
digits and dashes, and a conversation id goes on a command line only when it is letters,
digits, `.`, `_` and `-` starting with a letter or digit, so it can carry neither shell text
nor a flag; another agent's id is also single-quoted.

**Limit:** this separation is advisory against an agent that bypasses the `hangar` command. A
request file written outside any pane, or one with no pane named, cannot be told from the
owner's, and the daemon's socket (`SaveConfig`, `Phone`, `Stop`, `New`, `Fork`) does not know
who connected: the command line refuses the owner-only ones to agents, but a program talking
to the socket directly is not stopped. Closing that needs the connecting process's id from the
socket (`SO_PEERCRED` on Linux, `GetNamedPipeClientProcessId` on Windows) checked with the same
process-tree rule. The GTK window, which reads the same request files, still takes the account
a request carries.

**Would change if:** the socket learns its peer's process, or agents get their own operating
system user.

## A terminal grid keeps one drawing per pane; a crash reopens the window

**Problem:** on 2026-12-02 the window closed by itself and then closed again a few seconds
after every start, with `wgpu error: Validation Error ... In Queue::submit: Buffer with
'(wgpu internal) StagingBelt staging buffer' label is still mapped`. The saved layout had the
same session in both panes of a split, which "Abrir al lado" made easy to reach. Both panes
drew that session's terminal from one `terminal_view::Grid`, so the same `canvas::Cache` was
drawn twice in one frame at two places. iced_wgpu 0.14 keeps one GPU upload per cache
(`text::Storage`, keyed by the cache's id); a cache seen at a new place is prepared again,
through the same `cryoglyph::TextRenderer`. That renderer's `prepare` starts with
`staging_belt.recall()`, which asks to map again the buffer its first `prepare` wrote into the
same command encoder, before that encoder is submitted. wgpu-core refuses a submission that
uses a buffer waiting to be mapped (`QueueSubmitError::BufferStillMapped`), and wgpu's default
error handler panics. Direct3D 12 and Vulkan fail the same way: the fault is in the order of
calls, not in a driver.

**Decision:** three layers.

- `Grid` keeps a drawing (background and row bands) per surface it is drawn on, so a cache is
  never drawn at two places in one frame. A drawing not drawn since the last full clear is
  dropped at the next one. Previews are told apart by their place on screen, since the hover
  card and `Ctrl+K` may preview one session at once. The editor and the diff view keep one
  canvas cache per place (`hangar_editor::placed::PlacedCache`, four places at most), because
  "Abrir al lado" shows one editor in two panes.
- A plain launch of `hangar-next` runs the window as its own child and reopens it when it
  crashes (a panic, an abort, a fault; not a normal close, a reported failure or a kill), with
  a one-second pause. Three crashes within a minute stop the reopening; the next start says so.
  Nothing is reopened while Windows logs off or shuts down (`SM_SHUTTINGDOWN`); on Unix the
  end of a session arrives as SIGTERM or SIGHUP, which do not count as crashes. The supervisor
  holds a lock on `<state>/hangar-next/window.lock` for as long as it runs, so a launch during
  the pause waits for the reopened window and hands its options to it instead of opening a
  second one.
  The window shows "Hangar se cerró de forma inesperada y se volvió a abrir." after a reopen.
- A run that dies within 30 seconds of starting leaves a `starting` mark in
  `<state>/hangar-next/`; the next start copies `window.json` to
  `window.json.crash-<seconds>`, keeps the window's size and opens with one pane. Only the
  three newest copies are kept. A window that ends any other way (closed, killed, a reported
  failure) has its mark removed by the supervisor, so it does not count as an early crash.

In release builds an empty shader widget installs a wgpu error handler when it is first drawn
(iced hands the device only to a shader pipeline), so a single bad frame is logged to
`crash.log` and dropped instead of closing the window. Errors that keep coming (60 within
10 seconds) still end the run, so the supervisor and the safe start take over.

**Not chosen:** reopening from `hangard` when a client disappears without saying goodbye. It
needs a new message in the protocol, the daemon may run where it cannot open a window on the
desktop, and a window started by the daemon does not get the foreground. Windows'
`RegisterApplicationRestart` works only after a minute of uptime and only on Windows. A loop
in `packaging/unix/hangar-open` covers Linux only. Forking iced to make `cryoglyph` recall
after submitting is out of reach; the upstream defect is that a cached text upload prepared
twice in one frame recalls its staging belt mid-encoder.

**Would change if:** iced_wgpu stops sharing one upload between two draws of a cache in one
frame, or exposes the device's error handler.

## The window ends a held synchronized update itself

**Problem:** Claude Code wraps every frame in a synchronized update (`\e[?2026h` to
`\e[?2026l`), and the parser holds every byte in between until the end code arrives or 2 MiB
pile up. The daemon draws a held update once its 150 ms are up, but the window's client never
did. When the daemon dropped a slow client's queue, or the client reconnected in the middle of
a frame, the end code never came: the pane stayed on an old screen, and even the reset and the
fresh snapshot after `Redraw` were held behind the begin code.

**Decision:** `Session::feed` draws a held update whose time is up before parsing more output;
`Screen::reset` and `Screen::adopt` end any held update before the reset or the new size; and
the window's daemon thread calls `Client::expire_syncs` after every batch and while idle,
waking for the next one when it is due, so a program that went quiet in the middle of a frame
is drawn 150 ms later.

**Would change if:** the daemon guaranteed every client sees whole frames, for instance by
dropping a lagging client's queue only at a frame boundary.

## A screen's size reaches the daemon once it settles

**Problem:** dragging a window or split edge changes a terminal's size in cells on almost
every frame. Each size went to the daemon at once, the daemon resized the program's terminal
each time, and a program such as Claude Code redrew its whole screen for each one. A drag
could produce enough output to overflow the 8 MiB queue the daemon keeps for a client, which
then drops it and sends a full redraw.

**Decision:** the local grid follows the new size at once, so the pane redraws while dragging,
but the client sends the daemon a screen's size only after it stayed the same for 100 ms
(`RESIZE_SETTLE` in `hangar-client`). Thirty sizes in one drag cost the program one resize.

**Not chosen:** sending on mouse release. The size also changes without a mouse, when the
window is maximized, a pane is closed or the font is zoomed, and those would need their own
trigger.

**Would change if:** the program should follow the drag live, which costs one full redraw
per size.

## The chat presses Enter once Claude Code shows the message, and checks that it went

**Problem:** a message sent from the chat often stayed typed in Claude Code's prompt with
"enviando…" under its bubble forever. The chat typed the text and pressed Enter after a fixed
300 ms plus a little per byte. When Claude Code had not read the text by then (a busy machine,
a session that was just woken, a picture whose file it was still reading), the Enter arrived
in the same read as the text or while the picture was read, and was lost. The check after it
only knew a folded `[Pasted text #N]`, so a short message shown inline was never pressed again.

**Decision:** after typing, the chat reads the session's screen every 100 ms and presses Enter
once the input box shows the whole message: the box's text starts with the words, and every
long paste, attached file and picture this send added is there (`chat::prompt::echoed`). The
box is only the last block on screen: two plain `─` rules with a `❯` row first between them,
and under them only footer rows (hints, mode and status lines, a `/` or `@` completion list).
A dialog's `╭╮╰╯` frame never counts as the box, and nothing is pressed while the trust dialog
is on screen or a numbered choice carrying the `❯` pointer (`❯ 1. Yes`) is in or under the box,
since Enter there would approve a tool. His own numbered list typed in the box has no pointer
and does not count. Afterwards it looks at the box again after 1, 2, 4
and 8 seconds and presses Enter while the box still starts with the message
(`chat::prompt::unsent`), but never while a `/` or `@` completion is open. `[Image #N]` and
`[Pasted text #N]` marks the box held before the send are not counted, so his own draft is
never submitted. When the box does not show the message within 60 seconds, or still holds it
after every retry, no more Enter is pressed and that message's bubble says "No se pudo
enviar: el mensaje quedó escrito en la terminal. Presiona Enter ahí o reintenta." A session
with no screen attached keeps the fixed delay.

A wait of 5 seconds gave up on a message of 12 KB with a 46-line paste and a picture that sat
whole in the prompt, while the daemon took 2.5 to 4 seconds to answer one request. No Enter is
pressed during the wait, so a long one costs nothing; the screen is read every 100 ms for
5 seconds and every 500 ms after that.

Before typing, the chat waits until Claude Code can take the message
(`App::chat_type_when_ready`), reading the screen every 200 ms:

- **The session is asleep.** The daemon drops what is typed into a session with no terminal,
  so the message is typed once the session runs and shows its input box.
- **A dialog took the box's place** (`chat::prompt::blocked`): the trust dialog, or a numbered
  list with the pointer on a choice and no box under it. Words typed there would answer it.
- **An earlier message of the same chat is still on its way.** Typed after it, both would go
  out as one.

The message waits up to 120 seconds for those. A screen that shows neither the box nor a dialog
gets the message after 30 seconds of such screens, since it may be one this reading does not
know, and Enter still waits for the box. A message behind a failed one that is still in the prompt is not
typed at all.

A message that was given up on keeps its bubble until it goes or he discards it, with the
reason under it and three actions. The bubble also goes the moment the transcript shows a turn
of his that holds the message, even one Claude Code took late or took typed twice, so a message
that did go never stays marked as failed. "Reintentar" first checks the transcript for that
turn and types nothing when it is there, then presses Enter again when the prompt still holds
the message and types it again otherwise, "Copiar" puts his words and every long paste on the
clipboard, and "Descartar" removes the bubble. The window's log gets one line per message given
up on, with what the screen showed and none of his words.

Before he is asked, a message that did not go is sent again on its own, up to three times,
5, 15 and 45 seconds after each try failed (`AUTO_RETRIES`, `retry_wait`). Meanwhile its bubble
says "no se pudo enviar todavía: reintentando…", the session stays attached and later messages
wait behind it. Each try, his own "Reintentar" included, counts the clock's waits from that try,
not from when he wrote the message: counted from the first, a retry of a message older than a
few minutes was given up on by the next tick. Only after the last retry does the bubble show the
reason and its three actions.

A command a picker sends (`/model`, `/effort`), the retry of a failed request and a message
spoken in voice mode go out alone (`App::chat_command`): what he is writing in the box, its
long pastes and its attached files stay there.

A picture attached to a message still goes as its own bracketed paste of its quoted path after
the words, not inside one paste with them: Claude Code attaches a pasted path as a picture only
when every space-separated part of the pasted line is a path, and keeps a mixed line as text.
It reads the picture's file before it shows `[Image #N]`, and an Enter that arrives meanwhile
was lost or submitted the words alone, leaving the path typed in the prompt.

**Not chosen:** a longer fixed delay. It slows every message and still loses the Enter when
Claude Code is slower than the delay. Pressing Enter until the box empties with no limit: a
Claude Code that catches up late would read the extra Enters as more submits.

**Would change if:** Claude Code changes how it draws its input box, or the daemon learns to
tell the window when the program has read its input.

## A dialog of the terminal itself is answered from the chat

**Problem:** the chat drew a card only for what a call of the transcript explains: a
permission, a question, a plan. A dialog Claude Code opens with no call behind it (the trust
dialog of a new folder, a menu a command opened) showed only in the terminal, and the chat
looked stuck until he opened it.

**Decision:** when no call of the transcript explains the screen, the chat reads the terminal
alone (`App::terminal_prompt`). A numbered list with the pointer on a choice and no input box
under it shows as "La terminal pregunta" with its choices, and a click sends the choice's
number, as for a question. The trust dialog gets its own card with "Confiar en la carpeta" and
"No confiar": its digits do nothing, so the chat presses the down arrow, waits for a screen that
changed and presses Enter only once the pointer is on the trusting option; "No confiar" sends
Esc. A second click on the card within 6 seconds of a key is ignored, since the card stays until
the next screen arrives and its Enter would land on the dialog that follows.

**Not chosen:** pressing Enter after a choice's number, for menus that only move the pointer on
a digit. Two permission prompts in a row carry the same key and words, and the Enter meant for
the first could approve the second.

**Would change if:** Claude Code opens dialogs with no numbered list often enough to need their
own cards; today such a dialog holds messages back and is answered in the terminal.

## Files open with the system's program only when that cannot run them

**Problem:** a path in a message or a terminal opened through `cmd /C start`, which read `&`
in a file name as a second command, and the system's program for `.bat`, `.lnk`, `.js` and
similar files runs them.

**Decision:** on Windows a file opens through `ShellExecuteW`, with no shell in between; macOS
uses `open --` and Linux `xdg-open`. Programs and scripts (the `PATHEXT` list, script hosts,
shortcuts, installers, `.app` and `.command` on macOS, `.desktop` and executable files on
Linux) are refused with "Hangar no abre programas ni scripts por seguridad: <name>", and paths
on another machine (`\host\share`) are never opened or looked at.

**Would change if:** the user asks to run a script from Hangar; that would be its own action,
never a click on a path.

## A repository's language servers start only after the user trusts it

**Problem:** language servers run the repository's own code. rust-analyzer builds `build.rs`
and proc macros, typescript-language-server loads the repository's `node_modules/typescript`,
and on Windows npm's `.cmd` wrappers would find a `node.bat` in the repository first. Opening
the code view of a cloned repository was enough to run whatever it holds.

**Decision:** the daemon's server pool starts nothing in a repository the user has not
trusted (`hangar_lsp::Trust`). When the code view opens a file in such a repository, it asks
"¿Confiás en este repositorio?" with "Confiar" and "Ahora no". Either button's answer is kept
in `<state>/trusted-repositories.json`, keyed by the repository's main checkout (read from its
`.git` file without running git), so every worktree of a repository shares it. Esc records
nothing: the next window asks again. After "Ahora no" or Esc, the notice under the code view
says why there are no language tools and offers "Confiar en este repositorio". Repositories
already in Hangar's config are not trusted silently: they get the question once. Servers also
start with `NoDefaultCurrentDirectoryInExePath=1` on Windows.

The daemon says "not trusted" as an ordinary `unavailable` answer with a known message
(`hangar_proto::code::UNTRUSTED` or `DECLINED`), so a window from before this change shows the
message and keeps its connection. A window sends `CodeRequest::Trust` only after a daemon has
answered with one of those messages, so an older daemon never receives a request it cannot
read; both enums also read an unknown kind as `Unknown`, which the daemon answers with an
error.

**Would change if:** a server gains a mode that runs no project code; that one could start
without the question.

## A local artifact page reaches the browser at most once a second

**Problem:** an artifact page runs its own scripts, and every navigation or `window.open` it
started to another address opened the system browser. A script could open hundreds of tabs, or
send data out by putting it in the addresses it opened, without the user clicking anything.

**Decision:** wry does not tell whether a click started a navigation, so `hangar-view` limits
what a local page sends out (`Limiter` in `crates/hangar-view/src/lib.rs`): nothing in the
page's first second and at most one address a second after that; the same link may open again.
Downloads a page starts are refused.

**Known gap:** a script can still open one address a second with data in it, and a link the
user clicks less than a second after another is dropped. The webview keeps the navigation on the page's own
scheme either way, so nothing outside the page's folder is read.

**Would change if:** wry exposes whether a navigation followed a user gesture; then only those
open the browser and the limit goes away.
## The Windows pipe is named after the user's SID, and clients check who serves it

**Problem:** the daemon's pipe was `hangard-<USERNAME>`, created with interprocess's default
security descriptor, whose default DACL lets Everyone and Anonymous read it, and clients never
checked who answered. Another local user could create that pipe before the daemon started and
receive every keystroke a window sends.

**Decision:** the daemon creates the pipe as its first instance with an explicit descriptor,
`D:P(A;;GA;;;<user SID>)(A;;GA;;;SY)`, and every client (`hangar-client::connect` and the
daemon's own `server::connect`) reads the serving process's id, opens its token and refuses
the connection unless its user SID is the client's own. The pipe is named `hangard-<SID>` (and
`hangard-<SID>-<hash>` for a profile) so two accounts whose names clean up to the same text
never share a name. The owner check is what stops squatting: a SID is not secret either.

**Migration:** both directions keep working while old and new builds run side by side.

- A new client that finds no pipe under the new name tries the old `hangard-<USERNAME>` name
  once, with the same owner check, so a daemon that kept running across an update is reached.
- A new daemon also creates the old name, with the same descriptor and first-instance rule,
  and serves it on its own thread, so an old window, or an old `hangar` command that an agent
  runs inside a pane, still reaches it. Failing to create the old name is logged, not fatal.

Both go in one change, after one release in which every installed window, CLI and daemon is
the new build: then nothing looks for or serves `hangard-<USERNAME>`. Until then the old name
is as protected as the new one, since it carries the same descriptor and clients check the
owner on both.

**Not chosen:** switching both names at once with no fallback. Client and daemon ship together,
but the daemon outlives the window by design, and agents keep calling whichever `hangar` binary
their shell found, so an old client and a new daemon do meet in practice.

**Would change if:** interprocess grows a way to name the pipe's server identity, or Hangar
moves to a per-user private namespace; then the token lookup in `hangar-proto` can go.

## Files Hangar creates on Unix are private to the user

**Problem:** Hangar never set a umask, so its folders were `0755` and its files `0644`. On macOS
the state folder lives in `~/.local/state/hangar` under a home other users can list, and holds
the daemon's log, the event history, screenshots, phone uploads, reviews and the session list.

**Decision:** the daemon and the window create the config and state roots as `0700` and set
that mode on roots that already exist. Other users cannot enter a `0700` folder, so the mode of
anything below it no longer matters to them. Nothing inside the roots and no other folder is
touched, so a repository or a file the user loosened on purpose keeps its mode. Files written
through `write_atomic` (the config, the session list) also get an explicit `0600`.

**Not chosen:** `umask(0o077)` at startup. Hangar's terminals are its child processes, so every
shell, agent and build in them would inherit it and create `0600` files and `0700` folders in
the user's projects, which breaks Docker bind mounts, web servers and deploys that expect other
accounts to read them. Also not chosen: walking the state folder to fix every older file, since
the roots at `0700` already keep other users out and a walk could change files the user chose.

**Would change if:** Hangar ever needs to share a file with another account; that file would
then be created with an explicit mode instead.

## A config that cannot be read is kept, never replaced with defaults

**Problem:** `Config::load_or_seed` treated any read or parse error as "no config" and saved
defaults over the file, so a trailing comma typed by hand lost every project, session record
and the phone token. `hangar` commands that agents run call it too, so any of them could do it
outside the daemon.

**Decision:** a first config is written only when the file does not exist, and only by the
process that owns it, `hangard`, which says so with `own_config_file()` before loading. When the
owner cannot parse the file it renames it to `config.json.broken-<milliseconds>`, logs where it
went, and starts with defaults. Any other process, and any read error such as a file locked by
another program, uses defaults in memory, leaves the file where it is and refuses to save for
the rest of its life. A read error is retried twice, 50 and 100 ms apart, first, since on
Windows an editor or antivirus often holds the file only for a moment.

**Not chosen:** refusing to start the daemon on a broken config. The windows and the agents'
sessions depend on the daemon, and the renamed copy keeps everything for the user to repair.

**Would change if:** the config gets a schema version and a migration path; a file from a newer
version would then be told apart from a broken one.

## The daemon finds turn ends, the window decides when to speak

**Problem:** reading turns aloud needs to know when an agent finished and what it said, for
Claude Code and for agents with no hooks, and to speak only where the user is looking.

**Decision:** `hangard` publishes each session's last finished turn in `SessionDetail.turn`.
Claude's turn ends on `Stop` (working to done, so a permission prompt mid-turn is not an end)
and its text is the transcript's last reply, read once as soon as the turn ends. Any other
agent's turn ends when its screen state leaves working and stays quiet for `QUIET_READY_MS`;
its text is the screen below the last line typed into the session, which the daemon already
sees in `input`. The window keeps which turns were heard (`speech::rules::Heard`) and speaks
the one on screen, or the latest unheard one when its session opens. A turn the switches
silence counts as heard, so turning the voice on later does not play a backlog.

**Not chosen:** speaking from the daemon. It has no idea which session is on screen per
window, and two windows would speak twice.

**Would change if:** agents other than Claude Code get a hook that reports their reply.

## Speech providers are programs and HTTPS calls behind two small traits

**Problem:** the user wants the system voices, Gemini, Vertex AI, ElevenLabs and anything else,
and tests must never call a real service or play audio.

**Decision:** `speech::provider::Voice` (text to audio) and `Summarize` (text to text), with
`Transcribe` shaped the same for speech to text. One match arm per provider builds them from the
`speech` settings; `command` lets anything else plug in through stdin and environment
variables. HTTPS goes through the system's `curl` with its config on stdin, so the API key is
never on a command line. `pipeline::run` makes the next piece of speech while the current one
plays, stops everything within 25 ms through one `Stop`, and keeps each finished answer's audio
so a replay costs no call. Tests fake `Voice`, `Summarize` and `Play`.

**Not chosen:** an HTTP crate (none is in the workspace, and `curl` ships with Windows 10+,
macOS and every Linux desktop); an audio crate for playback (`PlaySound` on Windows and the
system's player elsewhere play a WAV with no new dependency).

**Would change if:** low latency needs streaming audio as it arrives, which `curl` to a file
cannot do.

## API keys live in a private file, not in config.json

**Problem:** `config.json` is copied between machines, pasted into issues and read by every
`hangar` command; a key there leaks.

**Decision:** each key is read from its environment variable, else from
`<config folder>/speech/<service>_key`, written by Ajustes with mode `0600` or, on Windows, a
protected access list naming only the current user. The screen shows the last four characters
and where the key comes from, never the key.

**Not chosen:** the system keychain. It needs a new dependency per platform and a session bus
on Linux, which a headless daemon may not have.

**Would change if:** a keychain crate lands in the workspace for another reason.

## "Escuchar" shows only while the voice is on

**Decision:** the replay button under each answer appears when `speech.enabled` is on, so the
row stays as it was for users who never use the voice.

**Would change if:** users ask to hear one answer without turning on reading every turn.

## The microphone without an audio crate

**Problem:** a spoken conversation reads the microphone as a stream, to hear when the user
stops talking, where dictation records a file between two key presses.

**Decision:** `speech::listen::Mic` hands out 16 kHz samples. Windows reads them with `waveIn`
through `windows-sys`, already a dependency; Linux and macOS read raw samples from the
standard output of a recording program (`pw-record`, `parec`, `arecord`, `rec`, `ffmpeg`).
`Vad` ends a turn after 0.9 s quieter than a noise floor that follows the room, and asks for a
louder voice while Hangar speaks so its own voice in the speakers does not interrupt it.
Tests feed `listen` a scripted `Mic`.

**Not chosen:** `cpal`. It covers every system in one API but adds a tree of dependencies, and
on Linux it builds against ALSA headers that a plain machine may not have.

**Would change if:** echo from the speakers keeps cutting replies; then echo cancellation, or
not listening while Hangar speaks, would be needed.

## A conversation asks the agent for spoken answers in the message itself

**Problem:** coding agents answer with long replies, lists and code, which nobody wants read
aloud. Hangar cannot change an agent's system prompt, and it has to work with any agent.

**Decision:** each message said in a conversation ends with one line, `conversation::NOTE`,
asking for one short step and a question. It goes on the same line so every agent receives it
as one prompt. The transcript parser drops it, so the conversation view shows what the user
said. Replies are read as written; only a very long one is summarized.

**Not chosen:** a hook or a `CLAUDE.md` rule, which only Claude Code would read and which
would also change the sessions typed into.

**Would change if:** agents gain a way to receive a per-message instruction out of band.

## The agent writes what is spoken, in a block the chat hides

**Problem:** a separate summarizer retold long answers in one or two sentences and lost the
context: asked why a backend ticket was needed, the voice said "to close a gap in the backend"
without saying which gap. Only the agent knows what matters in its own work.

**Decision:** while the voice is on, each message sent from the conversation box ends with
`script::NOTE`, asking the agent to end its reply with a `hangar` block of type `voice`: a
spoken script in the user's language, or segments that each show a `hangar` block or a picture
while they are said. Hangar says it word for word and the Markdown reader drops the block. The
summarizer stays as the fallback for replies with no script, with a conversational prompt.

**Not chosen:** a Claude Code hook, which only Claude Code would run and which would also
change sessions typed into directly; a second model call to write the script, which costs time
before every reply and knows less than the agent.

**Would change if:** agents gain a way to receive a per-message instruction out of band.

## The spoken language follows the user, not the answer

**Problem:** the language was read from the answer first, so an agent that replied in English
to a user writing in Spanish was spoken in English, and a short English reply was read as
written.

**Decision:** `speech.language` first, then the language of the user's message (without
Hangar's notes) or the one he spoke in a conversation, then the answer's. A reply in another
language than the one chosen goes through the summarizer to be retold in it.

**Would change if:** users mix languages within a session often enough that the last message
is a poor guide.

## A view of several projects keeps its first project where older readers look

**Problem:** the project filter chose one project, saved as `project` in `config.json` and in
every saved view. The filter now takes several, and the GTK window, the phone and a `hangar`
built before the change all read that one field.

**Decision:** `project` stays the first chosen project and a new `more_projects` holds the
others (`ViewRecord::chosen_projects` joins them). A filter of one project is written as
before, and an older reader shows the first project of a view that chose several: fewer
sessions than the view holds, never the sessions of a project the view left out. A view is
named by all of its projects: `control::allowed` refuses a filter, a save or a delete that
names a project of another account, and the daemon deletes only the view whose projects are
exactly the ones named, so an agent cannot reach a view that also shows the other account's
projects through its first one.

**Not chosen:** replacing `project` with a list, which an older reader would read as no
project filter and so show every project; a list beside an untouched `project`, with the first
project in both, which lets the two disagree.

**Would change if:** the GTK window and the phone read `more_projects`, after which one list
would do.

## The Claude account folders come from the accounts file

Transcripts, skills and commands are looked for in the personal folder `~/.claude` and in the
folder of each profile `~/.claude-accounts.json` names (`accounts::config_dirs`). The file is
read once per process, so a profile added or renamed there is seen after Hangar restarts. A
trial profile keeps its copies of transcripts in one folder per account, named as the
account's folder without its dot.

**Not chosen:** the fixed pair `~/.claude` and `~/.claude-work`, which stopped finding every
conversation of the second account the day its folder was renamed; scanning the home folder for
`.claude-*`, which also finds folders that are not accounts (`~/.claude-sync`) and finds an
account twice when a link points at it.

**Would change if:** sessions are started with a `CLAUDE_CONFIG_DIR` the file does not name,
after which the folders of the live sessions would have to be added.

## The header's buttons wait in menus that name each action

The pane header held some seventeen icon buttons: the session's views, the programs outside
Hangar, the layout and, in a conversation, up, down, search, the end, media, rails, subagents
and the two folds. Below 1280 px of pane they folded behind "⋯" and an icon alone did not say
what it did.

- They are grouped by what they are about into three header menus, "Código", "Vista" and
  "Conversación" (`app/header_menu.rs`). A menu is a popover under its button whose rows show
  the icon, the name and the shortcut, and it closes on a pick, a click outside or Esc.
- The conversation's search and "Ir al final" lost their buttons: Ctrl+F and End do the same,
  and the pill over the list still goes to the end.
- Only the narrow pane folds now; `FULL_HEADER_WIDTH` went with the fold it decided.

**Not chosen:** one menu with every action. A list of fifteen rows is slower to read than three
short ones whose button already says where to look.

## A task's pull requests are one tab, read inside Hangar as a diff

A ticket often spreads over several sessions and repositories, and its pull requests showed
only one at a time: the branch's on its card, the others as links in "En esta conversación".
The header's pull request button opens the session's Pull requests tab
(`hangar-next/src/app/task_prs.rs`), a tab like Artifacts because titles are long and each pull
request carries its author, branches, size, last change, review and checks. It groups them
into the ones the session opened, its branch's, the ones its agent named and the ones of the
task's other sessions (`hangar-core/src/task_prs.rs`).

- **What counts as the task's.** A pull request the session opened, its branch's, one its
  agent wrote in its own reply, and one attached with `hangar link`. A pull request that only
  appeared in a tool's output (a `gh pr list`, a file the agent read) does not count: one
  session listed 107 that way. Sessions share a task through their worktree only when it is on
  a branch of its own; a folder on `main`, `development` or no branch is shared by every task.
- **Where the details come from.** hangard asks `gh pr view` for `author`, `headRefName`,
  `baseRefName`, `additions`, `deletions`, `changedFiles`, `reviewDecision` and `updatedAt`
  with the title, and once more for merged pull requests stored before it asked for them.
- A click opens the page in the browser. "Ver cambios" opens the branch's whole diff in the
  code view of the session that has it checked out, which is the pull request's content
  without leaving Hangar.

**Not chosen:** GitHub's page inside the artifact viewer. That WebView2 loads only claude.ai
pages on purpose, shares the claude.ai sign-in, and would need a second sign-in to GitHub.
**Not chosen yet:** `gh search prs <ticket>` to find pull requests no session names; it is one
network call per ticket and the list already covers the sessions Hangar runs.

## The artifact page hands Ctrl+B and Ctrl+K back to the window

The artifact viewer's page is a WebView2 in its own popup window. Once clicked it holds the
keyboard, so Ctrl+B and Ctrl+K went to the page and the session list or Ctrl+K's box did not
open. A script the webview loads with every page catches those two chords before the page and
posts them to Hangar (`artifacts/web.rs`, `page_key`), which takes the keyboard back and runs
the action. Only those two messages map to an action, so a page cannot run anything else.

The code view keeps Ctrl+B for its own side panel, as VS Code does.

## A pasted pull request in Ctrl+K says which session owns it

Pasting a pull request's link in Ctrl+K lists every session that holds it. Sessions of one
ticket often all name the same pull request, so the list read as if each had it as its own.
Each row now says "PR de su rama" for the session whose branch it is, which comes first, or
"nombrado en su conversación" for the rest. A session's branch pull request finds it even when
its conversation never named it. A pull request opened from another repository's checkout has
no owning session in Hangar, so every row says it was named.

## The Artifacts view says which artifacts the session published

An artifact another session published showed in the same list as this session's own, because
`artifacts::Store::shared` copies the publisher's title, copy and dates into every session that
names it. The scanner marks `created` on what the session's own `Artifact` publish call made,
and `Store::shared` clears that mark on what it copies, so the view splits "Publicados en esta
sesión" from "Nombrados en la conversación".

## A pull request a session opened is that session's own

Agents often open pull requests from a checkout of another repository, so the branch of the
session's worktree has none and Hangar showed them only as mentions. Claude Code writes
`toolUseResult.gitOperation.pr` with `"action": "created"` after a `gh pr create`; hangard reads
it while scanning the transcript and marks that link `created` (scan version 5, so every
transcript is read again once). The card shows it when its branch has no pull request, the task's
list says "abierto en esta sesión", and Ctrl+K says "abierto aquí" and puts that session first.

## Extra windows share hangard and keep their own state folder

A second window of the same profile lets one window follow one project and another a second
one. hangard already serves several clients, so an extra window is one more client: no second
daemon and no copy of the sessions. `hangar-next --window <name>` (what "Nueva ventana" starts,
with the first name from 2 to 9 no open window holds) keeps its layout, its code view state,
its crash marks and its lock in `state/hangar-next/windows/<name>`, and its session filter in
its own `window.json` instead of `config.json`, so neither window rewrites the other's. The
marks, drafts and events seen stay shared, because they describe sessions, not a window.

- **Cost.** An extra window does not ask `gh` every 90 s, since hangard asks for every session
  already. Toasts go to the window whose filter shows the session (see "Hangar plays its own
  chime and lights its taskbar button").
- **Taskbar.** Windows groups windows by AppUserModelID; an extra window names its own,
  `dev.keven.Hangar.window.<name>`, so it gets its own button, and its title starts with
  "Hangar <name>".
- **A letter per window.** A window can carry one letter or digit, drawn with a built-in 5x7
  pixel font into a circle over the logo, so two windows differ in the taskbar and Alt+Tab
  without an icon file per window. An extra window also sets its AppUserModelID, relaunch
  command, name and `icon.ico` on its HWND through COM, because Windows otherwise pins the
  program itself and a pinned button would open the first window. Windows with a letter are
  the ones he keeps, so the first window reopens them when it starts.
- **Not chosen yet:** routing `hangar show`, `open`, `filter` and `shot` to a chosen window.
  The protocol has no window id, so hangard sends them to the window that connected last.

## An unsent message is kept on disk

Closing Hangar, a crash or a restart of the window used to lose what was typed, attached or
pasted in a conversation's box. The window now writes the box to
`state/hangar-next/chat-draft/<session>.json` whenever it changes (off the window's thread)
and puts it back the first time the conversation opens in a window. Attached files are
already copies under the state folder, so the draft keeps their paths and drops the ones that
were deleted. The file is per session, not per window, so a second window shows the same
draft; if both edit it, the last change wins. Sending or clearing the box deletes the file.

## Hangar plays its own chime and lights its taskbar button

A session that needs the user played the system's notification sound, the same one every
program uses, and left no trace once the toast faded. The window now synthesizes a two-note
WAV in memory and plays it with `PlaySoundW`, with the toast's own sound turned off, so no
sound file ships with Hangar. It also calls `FlashWindowEx` with `FLASHW_TIMERNOFG`, which
keeps the button highlighted until the window comes forward, the way chat apps do. Each window
does this for the sessions its own filter shows: the first open extra window by name whose
filter shows a session tells about it, and the first window tells about every session no
extra window shows, so a session is never told twice and never left silent. A toast's click
reaches the process that showed it, so it opens the session in that window.

## Selecting text in the chat only selects it

A selection showed "Citar en la respuesta" above the box, and the button got in the way every
time he selected text to copy it. It is gone; "Responder" under an answer still quotes the
whole answer into the box.
## An agent shows its work as a presentation over the whole window

`hangar present` opens a layer that covers the window, one slide at a time, instead of a
panel beside the conversation. The user asks to be shown something and stops working on
anything else while he looks, so the slide gets all the room, and arrows are enough to go
through it. The deck is built by the command line, so a mistake is the agent's error to fix and
the window never reads a deck file itself.

**Not chosen:** a side panel, which leaves a video or a page at a third of the window; any web
address inside the window, which would turn the webview into a browser an agent can point
anywhere, so only claude.ai pages embed, as in the artifact viewer.

**Would change if:** the user wants to keep working while a presentation stays on screen,
after which it could live in a pane tab like the artifact viewer.

## The chat keeps the turn he reads still while turns arrive below it

The chat list stays anchored to its end, so loading older turns above him never moves it, and
the app scrolls by the height that changed below the turn at the top of the list whenever he is
away from the end. Without that, every turn that arrived, and every card that grew or folded
below him, shifted what he was reading by its height.

**Not chosen:** anchoring the list to its top, which would move it on every page of older turns
and stop following the end; measuring the change from the list's whole height, which cannot
tell a page loaded above from a turn added below.

**Would change if:** iced's scrollable learns to keep a child in place by itself, as the
browser's `overflow-anchor` does.

## The reply to a finished background task shows as one line

When a subagent or a background command finishes, Claude Code writes a `<task-notification>`
into the conversation and the agent answers it in a turn of its own. That answer used to show
as a full message between the user's own messages, took the "📍 Estado" line of the session,
and folded back the message the user was reading. The chat now folds every agent turn that
answers a notification down to its first line, leaves the estado and the open message to the
user's own conversation, and keeps the notice row above it, so he still sees what finished and
can open the reply with a click. The global agent instructions ask for that first line to carry
the result and its link.

**Not chosen:** running the work in a separate Hangar session, which keeps the main agent from
knowing the result; hiding the reply, which would lose the link to what was made.

**Would change if:** Claude Code stops answering task notifications with a turn of its own.

## A new worktree takes a checkout made ahead of time

Making a worktree used to wait for a `git fetch` (1 to 2 s) and then for git to write every
file of the repository, 8.3 s for a large web repository on Windows. After the
first worktree of a repository, the daemon now keeps one spare checkout of it in
`<workspaces_dir>/.hangar-spares/<repo>`, detached on the default branch. A new worktree on a
new branch moves that folder into place and switches it to the branch, which writes only the
files the default branch changed since (0.8 s for the same repository), and the daemon makes
the next spare in the background.
Every 5 minutes the daemon fetches each repository that has a spare and moves the spare to the
newest default branch, so a worktree starts from a base at most that old. Hangar's lists of
worktrees leave the spares out.

**Not chosen:** opening the session before the worktree exists, which would start Claude Code
in a folder that is not there yet; fetching in the background only, which saves the 1 to 2 s
of the fetch but not the checkout; asking the user to exclude the workspaces folder from
Defender, which leaves it unscanned.

**Would change if:** a base up to 5 minutes old causes conflicts often enough to matter, or the
extra checkout per repository costs too much disk.

## The chat reports its scroll only after it leaves the drawn margin

Every message the chat list published while scrolling rebuilt and laid out the whole window,
about 9 times per wheel notch, and the list drew 900 px of turns on each side. The list now
draws 300 px beyond the viewport and holds its position reports until it has moved 100 px, or
changed size, or crossed an offset the window reacts to; the newest held report goes out 120 ms
after the scroll stops. `Smooth` (`chat/smooth.rs`) does the holding for any message its
`judge` marks as waitable. Numbers are in `performance.md`.

The window also stops asking for the integrated GPU, presents in mailbox mode on Windows,
draws without multisampling and runs at above normal priority, so a build that loads the
machine delays it less.

**Not chosen:** iced's `lazy` around the turns, because it needs elements that own their data
(`Element<'static>`) and the turn views borrow the app's state throughout; priority class high,
which can starve the system when the window spins; keeping multisampling, which nothing in the
window needs except canvas edges.

**Would change if:** held reports make the "more below" pill or paging late enough to notice,
or the discrete GPU's power draw bothers a laptop user more than the frame time helps (set
`WGPU_POWER_PREF=low`).

## A terminal paints a row again only when its cells changed

**Problem:** scrolling a terminal's history while its program printed, and gliding through it,
painted every row band of the grid on the CPU each frame. alacritty marks the whole screen
damaged whenever its output scrolls, also while the view stays still in the history, so the
window rebuilt and painted all rows; and a touchpad or a wheel glide part way through a row
drew the rows moved by that part into the cached bands, so each glide frame painted them all.

**Decision:** two changes, measured in `docs/performance.md`.

- `Screen::update` compares each row it rebuilds with the row the view holds and reports
  only the rows whose cells differ. It does not trust alacritty's damage to say what changed,
  only to say what surely did not, so an alternate screen, a palette change or a selection is
  caught by its cells with no special case.
- The pane draws through its own widget, `terminal_view::Terminal`, which runs the canvas
  program's events unchanged and draws the cached bands moved by the part of a row, inside a
  layer that clips them to the pane. The row coming into view and the cursor and marks are
  drawn each frame; the scrollbar gets its own layer so it stays over the moved rows. Each
  band is still drawn at one place per frame, so the rule in "A terminal grid keeps one
  drawing per pane" holds.

**Not chosen yet:** a custom iced `shader` widget that keeps the glyphs in a GPU atlas and
draws the grid in one instanced pass, as Alacritty, WezTerm and Zed do. It is the step that
removes the remaining cost, a band painted again on the glide frames that cross a whole row
and the text prepared again on the GPU for every band that moved. The plan:

1. A `shader::Primitive` per pane holding a buffer of cells (position, glyph id, colours,
   flags) for the rows on screen, written only for the rows `Screen::update` reports.
2. A glyph atlas filled by rasterizing with the `cosmic-text` swash cache iced already
   ships, keyed by character, font and style, so wide characters and the symbol font keep
   their columns.
3. One instanced draw for the backgrounds and one for the glyphs, with the part of a row as
   a uniform, so a glide moves the whole grid with no new upload.
4. Underlines, the cursor and the marks stay in the canvas layer drawn over it.

It is several hundred lines with its own WGSL and needs a manual check on both GPUs, so it is
a task of its own.

**Not chosen:** a canvas cache per row, kept by the row's cells in one glyph atlas group and
drawn at the row's new line when output scrolls, so only rows with new cells shape text. It
was measured on 2026-12-22 (`perf_terminal_under_load`, `docs/performance.md`): the rows
painted fell from 8 to 40 a frame to 1 to 6, but the GPU time of the changed layers went up for
Claude Code's subagents and diffs, because each moved row is one more text upload prepared
again and one more mesh. Text shaping was not the cost the bands paid.

**Would change if:** the GPU text preparation turns out to dominate a glide frame in a
measurement with the GPU included, which makes the atlas the next change.

## Hangar trusts the folders it made in Claude Code's config before starting it

**Problem:** a new worktree or free chat still opened on Claude Code's "trust this folder"
question. The daemon answered it by reading the screen: it waited for the dialog to draw, saw it
on its next 500 ms tick, pressed the down arrow, waited 1.2 s for the redraw and pressed Enter,
so every new session lost about 2 to 3 s and showed the question to the user meanwhile.

**Decision:** before Claude Code starts in a folder Hangar made (`control::made_by_hangar`), the
daemon sets `projects["<folder>"].hasTrustDialogAccepted` to `true` in that account's Claude
Code config: `~/.claude.json` for the personal account, `<config folder>/.claude.json` for
another, every account's when the wrapper is still to ask which. Claude Code's own "workspace
has not been trusted" message names this field as the way to trust a folder by hand, and the
worktrees Orca made already have entries that hold only this field. The folder's own entry is
written, never a parent's: Claude Code hides the dialog under a trusted parent but still drops
the folder's project settings, which it looks up by exact path. Claude Code rewrites that file
whole while it runs, so Hangar reads it, changes the one field, writes its own temporary file
and renames it into place only if the file still holds what it read, starting over up to three
times; a file already trusted is not touched. The screen answer stays as the fallback, and the
follows that run it now look every 100 ms instead of every 500 ms.

This reverses "Writing the folder into Claude Code's trust list in `~/.claude.json` was not
chosen" in the entry on the account question.

**Not chosen:** trusting the workspaces and chats folders once, which writes the file less often
but leaves each worktree's project settings ignored; a lock shared with Claude Code, whose
locking is not documented.

**Would change if:** Claude Code gains a flag or setting to trust a folder at launch, or moves
the trust record out of `.claude.json`.

## The daemon writes its logs and lists on a thread of its own

**Problem:** `hangard.log` showed the tick's publish step at a median of 79 ms and peaks of 6.9
to 9.9 s, once 36.8 s; meanwhile the window saw Claude Code's screen late and chat sends timed
out. Every client request and the tick wait for the daemon's one state lock, and several things
did disk work under it: each event rewrote `events.json` (139 KB) with a flush to disk, the
links pass rewrote `links.json` (292 KB), each survey read two hook files per session, and the
phone view listed the chats folders and locked every terminal's grid. `publish` also wrote
`sessions.json` before telling the clients, and told them nothing when the write failed. On a
machine whose disk is busy with builds, one flush can take seconds.

**Decision:** those reads happen before the lock is taken, and `events.json`, `links.json` and
`sessions.json` are handed as bytes to one writer thread (`hangard/src/saves.rs`) that keeps
only the newest bytes of each file; the clients hear of a change whatever the disk does. A stop
waits for the writer. To find the next stall, the state lock logs any hold or wait over 500 ms
with the place that took it, and a tick over 1 s is logged at once with its slow parts.

**Not chosen:** writing `config.json` on that thread too. Requests answer only after the
session list is on disk, the e2e tests read it right after the answer, and a daemon killed
between the answer and the write would lose a session; it stays a flushed write under the lock
until the lock log shows it holding for long.

**Would change if:** the lock log names `persist` as a slow holder, or the event log has to
survive a crash to the last event.

## A key is written to its terminal before the daemon notes it

**Problem:** every key a window sent took the daemon's state lock to find its terminal and
note who typed, before it was written to the program. The tick holds that lock while it
surveys every session and while it saves `config.json`, and the log of the installed daemon
shows ticks of seconds. A key then waited with every key behind it on the same connection.

**Decision:** each connection keeps the terminals it typed into (`hangard/src/typing.rs`),
by weak reference, and writes a key there at once. Only the first key to a session, or the
first after its program ended, looks the terminal up under the lock. Noting the key (the
typist, the terminal's size, the turn being typed) runs on a thread of the connection's own,
in order, and the connection waits for it before it drops the client.

**Cost:** when a second window starts typing into a session, the terminal takes that
window's size just after the key instead of just before it.

**Would change if:** the state lock is split so the sessions' terminals have one of their own.

## The echo of a key skips the window's output pace

**Problem:** the window hands terminal output to its update at most once per frame of the
screen (`link::FRAME` and `PACE_US`), so a session streaming output costs one update per
frame. An echo that arrived just after a batch waited out that pace, up to a frame (16.7 ms at
60 Hz), before the update even saw it.

**Decision:** the client marks a screen typed into and reports its first output after that
(`hangar_client::Echoes`). The pace waits on it, so that output goes in a batch at once. Only
one output per key ends a wait, so a flood still costs one update per frame.

**Would change if:** iced draws a frame without a full update, letting output reach the
screen without going through the update loop.

## The daemon takes the agents off Windows' power throttling

**Problem:** Windows treats a program with no window of its own as background work and runs it on
the efficiency cores. On a laptop with 12 fast logical processors and 4 slow ones, measured on
2026-12-23, the 4 were at 100% and the others under 25% while 13 agents and 4 dev servers
worked. A busy loop with no window got 16 to 27% of a core, and 92 to 99% off throttling.

**Decision:** `hangard/src/speed.rs` looks at the processes every 250 ms and takes each new one
under the daemon, the window or Portless Studio off throttling with `SetProcessInformation`. A
program that chose its own throttling keeps it. The setting is not inherited, so the tree is
followed instead of set once.

**Cost:** background work draws more power, also on battery. A command shorter than the look
may finish throttled.

**Would change if:** Windows lets a parent or a job pass the setting on to what it starts.
