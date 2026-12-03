# What the new client adds on top of parity

The GPU client (`crates/hangar-next`) first keeps everything in `docs/client-parity.md`. This
document lists what it adds, ordered by how much time each item saves in a normal day. Nothing
here removes or weakens a parity item; each section names the items it builds on.

The day these are designed for: eight to fifteen Claude Code sessions open across hangar,
runway, webapp and web-backoffice, each in its own worktree, each tied to a ticket and often a
pull request. The user starts work in one session, switches to another when it asks something,
leaves for a meeting, and comes back to a sidebar where four things changed and he has to open
each card to learn what. Every agent reply ends with two lines, `📍 Estado: ...` and `⏭️ Te
necesito para: ...`; the app reads only the second one today (`chat::last_need`). He drives
everything from the keyboard (LazyVim, tmux, Zellij), reads the interface in Spanish, and
expects it never to stall.

The mock of every screen below is `crates/hangar-next/brand/preview.html`, one screen per
`#hash`. "Daemon support" means `hangard` or
`hangar-proto` (`crates/hangar-proto/src/lib.rs`) needs a change; "client only" means the
client can build it on the protocol as it is.

| Order | Improvement | Keys | Daemon support |
| ----- | ----------- | ---- | -------------- |
| 1 | Bandeja: answer every waiting session in a row | `Ctrl+Space i`, then `j` `k` `1`-`9` `e` `s` | Yes: snooze field |
| 2 | Mientras no estabas: what changed while away | `Ctrl+Space m`, opens alone after 15 min away | Yes: event log |
| 3 | The `📍 Estado` line on cards and the hover card | none | Small: parse in the snapshot |
| 4 | Leader key with a guide of what each key does | `Ctrl+Space`, then one letter | No |
| 5 | Session list driven by `j` `k`, `Alt+1`-`9`, `Ctrl+Tab` | `Ctrl+Space s` | No |
| 6 | Split the main area into several sessions | `Ctrl+Space w v` / `w s` / `w h j k l` / `w z` / `w q` | No |
| 7 | Contexto: PR checks, reviews, ticket, local servers | `Ctrl+Space c` | Yes: PR lookups, routes |
| 8 | Ctrl+K with a live preview and actions per result | `Ctrl+K`, `Tab` | No |
| 9 | Dictation by holding F8, anywhere | hold `F8` | No |
| 10 | No molestar for a while, nothing lost | `Ctrl+Space z` | Small: config flag |
| 11 | A client that never hangs and says when hangard is gone | none | Small: ping |

## 1. Bandeja: answer every waiting session in a row

**Problem today.** Three sessions ask something at once: the daemon work wants a retry count,
the brand session wants a font, and RUN-51 wants permission to run `pnpm e2e:api`. Today each
one takes a click on its card, a read of the terminal, the answer, then a hunt for the next
amber card. The attention row (parity 86) names only the most recent one, and attention mode
(89) filters the list but still needs a click per session.

**What the client does.** A queue that shows one waiting session at a time, oldest first, in
the main area: its title, project, ticket and PR, what it is asking (the last screen lines, as
"Te está preguntando" already shows, parity 98), the `📍 Estado` line, and a reply box. When
the question is a Claude Code menu, its options are listed with their numbers and one key picks
one. Answering sends the input and moves to the next session at once; the answered session
leaves the queue when its state changes. A counter says "2 de 5". "Posponer" hides a session
from the queue and the attention row for 30 minutes or until its state changes, whichever comes
first; the card shows a small clock while it is snoozed.

**Keys.** `Ctrl+Space i` opens it (also from Ctrl+K, "Bandeja"). `j` / `k` next and previous,
`1` to `9` pick a menu option, `Enter` sends what is typed, `o` opens the session in full, `e`
marks it as seen ("leída", parity 62), `s` posponer, `Esc` leaves.

**Builds on.** Attention row and mode (86-89), "Te está preguntando" (98), reply box (102),
unread marks (62, 260), state dot shapes (28).

**Daemon support.** Sending the answer is a plain input frame, which the protocol has. The
snooze has to survive a restart and reach the phone, so the pane record gets an optional
`snoozed_until` (a new optional field in `config.json`, older readers ignore it) and
`hangar-proto` gets a `Snooze { session, until }` message.

Mock: `#inbox`.

## 2. Mientras no estabas: what changed while away

**Problem today.** The user leaves for 40 minutes. When he comes back, two sessions finished, one
asked and gave up waiting, PR #86 was merged and PR #87 got a failing check. The bell (parity
256) keeps only two kinds of event, and the cards show the present, so finding what changed
means reading every card and every terminal.

**What the client does.** When the window comes back after at least 15 minutes without focus,
or on demand, a panel over the main area lists what happened since the last time he looked,
grouped: "Te preguntaron", "Terminaron", "Pull requests", "Siguen trabajando". Each row is one
session with its glyph, title, the time it happened, and the `📍 Estado` line it left, so the
row says what was done without opening anything. Rows for pull requests say what changed
("#86 integrado", "#87: 1 check falló"). `Enter` opens the row's session; "Marcar todo como
visto" clears the panel and the unread marks of those sessions.

**Keys.** `Ctrl+Space m`; inside, `j` / `k`, `Enter`, `a` marks all seen, `Esc` closes.
The 15 minutes are a config value, `away_after_minutes`, with 0 turning the automatic opening
off.

**Builds on.** Notifications (256-261), the waiting reasons (45), the footer line (46), "Lo
último" (99), PR badges (42).

**Daemon support.** Yes. The daemon keeps a bounded log of state changes with their times
(entered "te necesita", ended, PR state changed), and the client asks for it with a new
`Events { since }` message; `docs/daemon.md` lists the notification list as a window feature
the daemon does not compute yet, and this moves it. PR changes need item 7's lookups in the
daemon.

Mock: `#away`.

## 3. The `📍 Estado` line on cards and in the hover card

**Problem today.** The card shows "te necesita: <what>" from the footer's second line (parity
46), but the first line, the one that says where the work stands ("tests verdes, falta el
PR"), is only visible by opening the session.

**What the client does.** Cards of sessions that stopped (listo, te necesita) show the
`📍 Estado` text as one more line in `text.secondary`, cut to one line; the hover card shows it
whole above "Lo último". A reply whose footer says "nada, sigo solo" keeps showing "no te
necesita", as today.

**Keys.** None; it is information.

**Builds on.** The footer line (46), hover card (97-99), and the layout rule that a row only
exists when it has content (43).

**Daemon support.** Small: `chat::last_need` already reads the footer; a sibling that reads the
`📍 Estado` line goes next to it in `hangar-core`, and the session snapshot carries both, so the
phone gets it too.

Mock: every screen's sidebar, and `#peek`.

## 4. Leader key with a guide of what each key does

**Problem today.** The window has more than forty shortcuts (parity 268-269, 154-155, 180-185),
most of them `Ctrl+Shift+<letter>`, and the footer can name only four. Holding three keys is
slow, and nothing shows the rest.

**What the client does.** `Ctrl+Space` starts a chord, as `Space` does in LazyVim. Half a second
later, if no second key came, a guide opens at the bottom of the window listing every next key
with its action, grouped (sesión, vistas, paneles, ir a), the way which-key does. Keys that start
a group (`w`, `g`) open the next level. Every `Ctrl+Shift` shortcut keeps working; the chord is
a second way in, not a replacement. The leader is configurable (`leader` in `config.json`) for
programs that need `Ctrl+Space`.

**Keys.** `Ctrl+Space`, then: `i` bandeja, `m` mientras no estabas, `s` lista de sesiones, `c`
contexto, `t` terminal, `h` conversación, `e` árbol, `d` cambios, `l` commits, `k` rama, `f`
abrir archivo, `/` buscar en los archivos, `p` pausar, `u` sin leer, `r` renombrar, `n` nueva
sesión, `z` no molestar, `w` paneles, `g` ir a (`g n` la que te necesita, `g p` el PR, `g t` el
ticket, `g s` el servidor local), `Ctrl+Space` again opens Ctrl+K.

**Builds on.** Every shortcut in parity 268-271 and the action list of the palette (242), which
the guide reads its labels from, so both stay in sync.

**Daemon support.** None.

Mock: `#leader`.

## 5. Session list driven by the keyboard

**Problem today.** Ctrl+Shift+Up and Down (parity 268) walk the sessions one by one in list
order, and everything else on a card (pause, unread, rename, close, the menu) needs the mouse.

**What the client does.** `Ctrl+Space s` moves the keyboard into the sidebar; a focus ring
marks the card. `j` / `k` move, `gg` / `G` jump to the ends, `Enter` opens and returns to the
terminal, `/` filters by typing, `p` pausa, `u` sin leer, `r` renombra, `x` asks and closes like
the "×" (36), `.` opens the card menu (56-66), `Esc` goes back. While the keys are held, each
visible card shows its number, and `Alt+1` to `Alt+9` open that card from anywhere. `Ctrl+Tab`
switches to the session that was on screen before, and holding it walks back further, like
`Alt+Tab`.

**Builds on.** Cards (27-52), card menu (56-66), next and previous session (268), rename and
pause (269).

**Daemon support.** None. The recent-session order lives in the client; it is not worth syncing.

Mock: `#leader` shows the focus ring and the numbers.

## 6. Split the main area into several sessions

**Problem today.** One session is on screen at a time. Watching a long build in one session
while answering another means switching back and forth, and the live preview (94) closes as
soon as the pointer leaves it. The roadmap already lists "Split a pane".

**What the client does.** The main area splits like Zellij or a vim window: two side by side,
two stacked, or a 2 x 2 grid, each pane a full session terminal with a thin header (glyph,
title, branch). The focused pane has an `accent.default` border; a pane whose session asks for
you gets an amber border even when it is not focused, so the split works as a small wall of
monitors. `w z` zooms one pane to the whole area and back, as Zellij's fullscreen does. The
layout is saved per window in `config.json`.

**Keys.** `Ctrl+Space w v` split beside, `w s` split below, `w h` `w j` `w k` `w l` move focus,
`w q` close the pane (the session keeps running), `w =` equal sizes, `w z` zoom. Clicking a
card while a pane is focused shows that session in the focused pane.

**Builds on.** Tabs and panes (145-157), the terminal (108-125), the roadmap item "Split a pane".

**Daemon support.** None to start: a client can attach to several sessions at once, each with
its own `Resize`. One limit to document: a session shown at two sizes by two clients takes the
size of the last `Resize`.

Mock: `#split`.

## 7. Contexto: PR checks, reviews, ticket and local servers

**Problem today.** The card shows the PR number and its state (42), but not whether CI passed
or whether a reviewer asked for changes, which is what decides the next step. Local dev servers
run in Portless Studio with names like `run-51.app.runway.localhost`, and finding the one that
belongs to a worktree means opening Studio.

**What the client does.** A panel on the right of the main area for the session on screen,
toggled with a key. Sections: "Pull request" (number, title, state, checks as passing, failing
and running counts with the failing check named, review decision, unresolved comments, a button
to open it); "Ticket" (key and link from `ticket_links`, parity 101); "Servidores locales" (the
Portless routes of this worktree with a green dot when they answer and the URL as a button);
"Rama" (commits ahead and behind the default branch, files not committed); "Links" (the PR,
ticket and artifact links found in the transcript, parity 100). The card's PR pill gains a
small check mark or cross when CI is done, and a card with a running local server shows its
name as a chip.

**Keys.** `Ctrl+Space c` toggles the panel; `g p` opens the PR, `g t` the ticket, `g s` the
first server.

**Builds on.** PR badge (42-43), links and "Abrir" (100-101), git rescans (336), accounts
(296).

**Daemon support.** Yes. PR lookups are window work today (`docs/daemon.md`, Known gaps); they
move to the daemon and add checks and review decision from the same `gh` call, so every client
and the phone see one answer. Local servers come from Portless Studio's route list, which
records the worktree of each route; the daemon matches routes to sessions by worktree. Both go
into the session snapshot as optional fields.

Mock: `#context`; the CI marks and server chips are in every sidebar.

## 8. Ctrl+K with a live preview and actions per result

**Problem today.** The palette (237-242) finds a session by name but shows nothing about it,
and the only thing it can do with a session is open it.

**What the client does.** Results put recent sessions first. A preview column on the right
shows the highlighted session: its last screen lines, the `📍 Estado` line, branch, PR and
servers, so picking the right one of three similar names needs no guess. `Tab` on a result
opens its actions (Abrir, Abrir en un panel nuevo, Pausar, Marcar como sin leer, Renombrar,
Abrir el PR, Copiar la rama, Cerrar), and `Enter` runs the first.

**Keys.** `Ctrl+K` or `Ctrl+Space Ctrl+Space`; `↑` `↓` or `Ctrl+J` `Ctrl+K` move, `Tab`
actions, `Enter` runs, `Esc` closes.

**Builds on.** Ctrl+K palette (237-243), card menu (56-66).

**Daemon support.** None; the preview attaches to the session like the live preview does.

Mock: `#palette`.

## 9. Dictation by holding F8, anywhere

**Problem today.** Dictation exists only in the conversation view, behind a microphone button
that is clicked to start and clicked to stop (221).

**What the client does.** Holding `F8` records; releasing it puts the words where the keyboard
is: the bandeja reply, the hover card reply, the conversation box, or the terminal input of the
focused session (typed, never sent, so the user reads it before `Enter`). A pill at the bottom
shows that it listens, for how long, and where the text will go. The microphone button stays.

**Keys.** Hold `F8`; `Esc` while holding cancels.

**Builds on.** Dictation (221-222) and its engine settings (`voice` in the config, 306).

**Daemon support.** None; the client runs the same engine.

Mock: `#split` shows the pill.

## 10. No molestar for a while, nothing lost

**Problem today.** During a call, every session that finishes raises a desktop notification and
a toast (257-259). The only way to stop that is to ignore it.

**What the client does.** "No molestar" for 30 minutes, 1 hour, or until turned off. Toasts and
desktop notifications wait; the attention row, the glyphs and the bell count keep working, so
the window still tells the truth when looked at. When it ends, what waited shows in "Mientras
no estabas" (item 2), not as a burst of toasts. The status bar shows "No molestar · 42 min".

**Keys.** `Ctrl+Space z`, then `1` 30 min, `2` 1 h, `0` until turned off.

**Builds on.** Notifications (256-259), toasts.

**Daemon support.** Small: the phone notices come from the daemon, so the flag and its end time
live in `config.json` where the daemon reads them.

Mock: the status bar of `#split`.

## 11. A client that never hangs and says when hangard is gone

**Problem today.** In the one-process app a slow redraw or a stuck call blocks every terminal.
The daemon split fixes the cause; the client still has to show it.

**What the client does.** Nothing on the UI thread waits on the daemon: every request shows its
result in place when it arrives, with a small spinner on the control that started it, never a
blocking dialog. If the connection to `hangard` drops, a bar says "Sin conexión con hangard. Los
agentes siguen corriendo." with the retry count and a "Reintentar" button; terminals keep their
last screen dimmed and refuse keys until the connection is back, so no keystroke is lost or sent
twice. The status bar always shows the daemon state.

**Keys.** None.

**Builds on.** The status bar, `docs/daemon.md` ("What a client does").

**Daemon support.** Small: a `Ping` message so the client notices a silent daemon within a
second instead of waiting for the socket to fail.

Mock: `#offline`.
