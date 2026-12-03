# Automatic mode: Hangar brings up the next session without taking control from you

This is a proposal, not a description of shipped code. It answers the user's request: "seria como un
modo automatico donde se me va presentando en pantalla lo que mas conviene ver en ese momento
habria que analizar coomo lograr esto", and his condition on it: "que haya una forma de que yo
pueda mantener el control y no se vuelva loco todo [...] que no esten moviendome y moviendome
entre sesiones porque me van a perder [...] se deberia de poder apagar lo mejor seria la que
lleva mas tiempo esperando". Nothing here is built yet.

Terms used below:

- **Session:** one Claude Code conversation running in its own pane, with a card in the sidebar.
- **On screen:** the one session whose conversation or terminal fills the main area. In the code
  it is `active`, set by `select` (`src/app.rs:3206`).
- **Waiting for the user:** a session that asked him something, finished without an answer from him,
  or holds something he has not read. The sidebar already computes this (`src/view.rs:322`).
- **Automatic mode:** a switch that lets Hangar change which session is on screen without a
  click, under the rules below.
- **Handing back:** The user pressing Enter in the session on screen, which sends his message and
  gives the turn back to the agent.
- **The next chip:** a small label at the top of the main area that names the session that would
  come next and how many are waiting behind it.
- **Hold:** a key that freezes the screen; nothing automatic moves it until he presses the key
  again.

## The goal, with an example

The user is writing a long prompt into session D. While he types, session A asks him to approve a
command, session B finishes a ticket and waits for review, and session C finishes too. Today the
sidebar moves A to the top and pulses it, the bell counts three, and he has to notice, decide
which one to open and click it.

With automatic mode on, nothing moves while he types into D, and nothing moves while he reads
D's answers. The next chip reads "Siguiente: A, te necesita · 3 esperando". When he presses
Enter in D, D goes back to work and A comes up. He answers A and presses Enter; B comes up,
then C. When nothing is waiting, the screen stays on the last session he answered.

## What Hangar already knows

| Signal | What it says | Where |
| ------ | ------------ | ----- |
| Session state | `te necesita`, `trabajando`, `listo`, `en pausa`, reported by hooks or guessed | `src/status.rs:12`, `src/pane.rs:470` |
| Why a session waits | asked, finished without an answer, unread, stalled, asleep, in that rank | `src/view.rs:250`, `src/view.rs:322` |
| When it started asking | the moment it entered `te necesita`, frozen until it leaves | `src/pane.rs:90`, `src/pane.rs:298` |
| Who spoke last | The user's last key against the agent's last activity | `src/view.rs:170`, `src/view.rs:336` |
| He is typing | the card's state is held from the first key until Enter, at most 2 minutes | `src/pane.rs:80`, `src/pane.rs:180`, `src/pane.rs:30` |
| He handed back | Enter clears the hold, the exact moment he gives the turn back | `src/pane.rs:189` |
| He is reading back | scrolling up in the conversation stops it following the end | `src/chatview.rs:88`, `src/chatview.rs:188` |
| He is pointing at the list | the sidebar already refuses to rebuild while the pointer is in it | `src/app.rs:3561` |
| Unread | the notification list, emptied for a session when it is opened | `src/notify.rs:69`, `src/app.rs:3214` |
| Paused | his decision to leave a session; it never waits for him | `src/view.rs:323` |
| A jump on request | `Ctrl+Shift+A` already jumps to the session that most recently asked | `README.md` shortcuts, `src/view.rs:470` |

What is missing:

- **The oldest waiting session.** Today's jump and the sidebar's attention order pick the newest
  one inside each reason (`src/view.rs:350`, `src/view.rs:470`). The mode needs the opposite.
- **What the mode itself did:** which session it brought up and when, for the cap on changes.
- **The screen-turn queue of S5** (agents waiting their turn for the screen) and **the account of
  each session** for S8. Both are being built in parallel in task T2 of
  `odd/tasks/agent-control.md`.
- **Unread survives only while Hangar runs** (`odd/tasks/attention-and-color.md`, L10), so after
  a restart the mode ranks only by state and by who spoke last.

## Decisions

### 1. Which session comes next (decided)

The user decided it: the one that has waited the longest. The order of reasons stays the sidebar's:
asked (`te necesita`) first, then finished without an answer, then unread, and inside each
reason the oldest first. Stalled and asleep sessions are never brought up automatically: a
stalled one needs a decision he takes from the sidebar, and an asleep one would start an agent
he did not ask for. Paused sessions are never candidates.

### 2. When the screen may change

**Problem:** The user's fear is being moved from session to session while he reads, losing his
place, and the mode becoming chaos. Any rule that changes the screen while he could still be
reading or about to answer fails him, however clever its timing.

**Options:**

- **(a) Change only when he hands back.** The screen moves only right after he presses Enter in
  the session on screen. An agent's reply he has not answered is never taken away, because the
  only thing that moves him is his own Enter.
- **(b) Suggest, never move.** The next chip names the next session, and one key takes him there.
  Hangar never changes the screen by itself.
- **(c) A timer.** Change when he has been idle for some seconds, a minimum time has passed on
  the session, and no prompt is half written. This was the first draft of this document.

**How each one handles his fear:**

| Concern | (a) on hand-back | (b) suggest | (c) timer |
| ------- | ---------------- | ----------- | --------- |
| Moved while reading an answer | never | never | yes, when he reads without touching anything |
| Moved while typing | never | never | never, the typing hold blocks it |
| How often it can move | once per Enter of his | never | as often as the timer allows |
| Effort per session | none | one key | none |
| Can he predict it | yes: "I press Enter, the next one comes" | yes | no, it depends on seconds |

**Recommendation:** (a) as the default, with the next chip of (b) always visible, and these
guards:

1. **One change per hand-back.** The mode changes the screen at most once per Enter he presses,
   so it can never move faster than he works. On top of that, at most one automatic change in any
   20 seconds, so a burst of short answers does not become a burst of changes.
2. **Never leave unseen output.** If the session on screen goes back to waiting for him before
   the change happens, for example a quick answer arrives a second after his Enter, the mode
   stays. The change also waits while he has scrolled up, while the pointer is in the sidebar,
   and while a palette, dialog or hover card is open.
3. **A short notice.** After his Enter the chip reads "Siguiente: A en 2 s · Esc para quedarte"
   for two seconds. Esc, any key, or a click cancels that one change, and the mode waits for his
   next Enter. The change uses the sidebar's existing 220 ms crossfade (`src/app.rs:6192`).
4. **Hold.** One key freezes the screen: no automatic change at all until he presses it again.
   The chip shows "En pausa automática" while it is held. This is for watching an agent work
   after sending it something, or for reading other tabs of the same session.
5. **His clicks always win.** Opening a session by hand, from a card, the palette or the phone,
   puts it on screen at once. The mode never moves him away from it until he hands back there.
6. **He sees what is queued.** The chip names the next session and the count behind it. A click
   on the chip opens the sidebar's attention view in the same order the mode will follow, so
   nothing it does is a surprise.

**Reason:** (a) ties every change to an action he took and finished. He presses Enter only when
he is done with a session, so the one moment the screen changes is the one moment he no longer
needs it, and he can predict the mode from that single sentence. (b) is the safest but is not
automatic: it is what `Ctrl+Shift+A` already almost does, and he asked for more than that. (c)
moves him while he reads a long answer without touching anything, which is exactly what he asked
to avoid. If (a) still feels like too much, the mode can fall back to (b) with one setting,
which is an open question below.

## Agents asking for the screen (S5)

S5 gives agents a queue: one agent at a time changes what is on screen, and the rest wait in
order. The mode does not run a second, competing queue.

- **With the mode on:** requests from agents join the same line as the sessions waiting for
  the user. At each hand-back, the agent at the head of the queue goes first; the mode's own pick
  of the oldest waiting session is used only when the queue is empty. Nothing, an agent request
  included, changes the screen except at a hand-back.
- **With the mode off:** requests from agents wait in their queue and nothing moves. The next
  chip still shows how many are queued, and `Ctrl+Shift+A` or a click serves them by hand. When
  he turns the mode back on, they are served from the head of the queue at his next Enter.
- **Hold** applies to agent requests too.

## The two Claude accounts (S8)

S8 keeps sessions of the personal account (`~/.claude`) and the work account (`~/.claude-work`)
from learning about each other, because they belong to separate organizations.

- **The mode itself is Hangar acting for the user**, who owns both accounts, so it picks from all
  his sessions, the same way the sidebar shows them all.
- **Agents never learn about the other account through the mode.** An agent waiting for a turn
  is told only that it is waiting and its position, never the titles or projects ahead of it.
- **He can limit the mode with a view.** The mode picks only from the sessions the sidebar's
  current view keeps, so a saved view of only work projects gives a work-only automatic mode.

## Turning it on and off

- **One visible toggle** in the header, next to the attention and ☕ buttons, lit while the mode
  is on.
- **A shortcut:** `Ctrl+Shift+J` turns the mode on and off, and `Ctrl+Shift+G` is the hold. Both
  are free in the shortcut table of `README.md` today. The Ctrl+K palette gets the same two
  actions.
- **Its state is always visible.** The next chip is there whenever the mode is on: "Automático ·
  Siguiente: A · 3 esperando", "Automático · nada pendiente", or "En pausa automática" while held.
  When the mode is off the chip is gone and the toggle is dark.
- **Turning it off is immediate:** a pending change is cancelled, nothing moves again, and queued
  agent requests wait as described above.
- **Phone:** the same toggle at the top of the list, with the state shown beside the header. In
  the first version it only switches the desktop's mode; it does not move the phone.
- **Off when Hangar opens,** like the ☕ switch, unless he decides otherwise.

## A small first version, then the rest

**First version (desktop only):**

1. A module with no window, in `hangar-core`, with one function: given the candidates, what is on screen,
   the queue, the hold and the clock, return "stay" or "show X because Y". Unit tested with
   literal candidates, as `view::tests` does today.
2. A record of the last automatic change, for the 20-second cap, and a flag for open dialogs.
3. The header toggle, the two shortcuts, the next chip and the two-second notice with Esc.
4. Agent requests from S5 join once T2 lands.

**Later steps:**

- The phone toggle, once the first version has run for a few days.
- When he is on the phone, the phone follows the mode instead of the desktop.
- Keep unread across restarts, so the unread reason survives one.

## Open questions for the user

1. Should the mode bring up sessions that only finished ("terminó, sin contestar") and unread
   ones, or only those that ask for you (`te necesita`)?
2. Should `Ctrl+Shift+A` also jump to the one that has waited the longest, so the key and the
   mode agree, or keep jumping to the one that asked most recently?
3. Do you want a "solo sugerir" setting, where the mode only shows the next chip and never moves
   the screen by itself?
4. Should the mode stay on after Hangar restarts, or start off each time like ☕?
5. While you use the phone, should the desktop keep changing sessions on its own?
6. Is limiting the mode to the sidebar's current view the right way to keep it to one account or
   one set of projects?
