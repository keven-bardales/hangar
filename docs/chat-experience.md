# Chat mode: a Claude Code session read as a conversation

> The GTK window this document compares against was removed on 2026-12-02 (`docs/decisions.md`,
> "The GTK window is removed; hangar-next is the app"). What it says about that window is history.

Chat mode shows a Claude Code session as its conversation instead of its terminal: his
messages, the agent's answers, the work the agent did between them, and a box that types into
the session. Claude Code keeps running in its real terminal in the daemon (`hangard`), so
switching back to the terminal loses nothing. This document describes chat mode in
`hangar-next`, the GPU client, as it is built today: what each piece on screen is, its keys,
where its code lives, how the conversation reaches it, where it differs from T3 Code and what
is still missing. How it got here (measurements, the engine's design, each round of changes)
is in the appendix at the end.

T3 Code is the reference: an open source chat client for coding agents whose chat view he
called "una experiencia de chat perfecta". Its components live in `apps/web/src/components/chat/`
of its repository; the names below (`MessagesTimeline`, `ChatComposer`) are from there.

## What it looks like

A session in chat mode fills its pane with, from top to bottom: the tab strip, the session
header with the conversation's chips and buttons, the list of turns, the footer row, and the
box. On a wide pane the list has a rail on each side.

```text
+-------------------------------------------------------------------------+
| ● tarea a × | >_ Terminal | Conversación | +       [⌕ Buscar Ctrl+K] 🔔 ☕ |  tabs
| ● hangar / [opus] [ctx 42%] [$1.20]   ↑ ↓ ⌕ ⇣ 🖼 ▥  [Chat|Terminal] ⋯ |  session header
|  Tus mensajes   |        reading column, 768 px        | En esta conv.   |
|  · arreglá …    |                    [ his bubble ]    | ⎇ branch        |
|  · corré …      | Trabajó 1m 36s ›  3 herramientas …   | Cambios vs …    |
|                 | The agent's answer, as plain text.   | Archivos …      |
|                 | Copiar  Responder  14:05             | Tareas, Enlaces |
| 📍 Estado: …  ⏭️ Te necesito para: …                                    |  footer row
| / Adjuntar 🎙 [ Escribí lo que quieras · / comandos ]  ⌨  Enviar        |  the box
+-------------------------------------------------------------------------+
```

### The session header and the Chat | Terminal switch

The session's tab names it ("tarea a"; a double click renames). The pane's header under the
tabs starts with the project as a prefix ("hangar /") and holds a segmented "Chat | Terminal"
switch, the one on screen lit, as T3 Code's `ProviderTerminalViewToggle`. In chat mode the
conversation's chips (model, context, use) and buttons (`App::chat_bar` in `app/chat.rs`: up,
down, search, to the end, pictures, rails) share that row, and below 1280 px of pane the
session's other buttons, "Plegar todo" and "Desplegar todo" wait behind "⋯". The top right
pane's tab strip also holds the window's Ctrl+K box, bell and lid switch, so two rows sit
above the first message (decision "Two rows above a conversation" in `docs/decisions.md`). It runs the window's mode actions, the same as `Ctrl+2` and
`Ctrl+1`; `Ctrl+3` is the code view, and in it neither half is lit. Code:
`App::pane_header` in `crates/hangar-next/src/app/shell.rs` places it; `App::mode_switch` in
`app/chat.rs` draws it; modes and their history are `app/modes.rs`.

### The reading column

The list, the footer row and the box share one centred column of at most 768 px of text plus
16 px on each side (`chat::side::COLUMN`, 800 px), T3 Code's `max-w-3xl`. On a narrower pane
the column fills it and keeps the 16 px. The column is worked out from the pane's own width at
layout, so split panes centre correctly. Code: `chat::side::columns`, `App::chat_body`.

### His messages: bubbles on the right

Each of his messages is a rounded bubble with a slightly raised background, aligned right and
at most 80% of the column wide, as T3 Code's `TimelineUserMessageRow`. A short message gets a
narrow bubble: the bubble is sized from its longest line (about 7.6 px a character), because
the selectable lines inside it always take their whole width. There is no "vos" head line.
Under the pointer, the bubble shows its time and "Copiar". Code: `App::turn_view`,
`bubble_width` in `app/chat.rs`.

### The agent's work fold

Everything the agent did between two of his messages, before its answer, folds into one row:
"Trabajó 1m 36s ›" with what ran beside it ("3 herramientas · Bash ×2 · Read ×1 · 1 falló").
A click opens it into the tool calls, thoughts and messages between them, each tool call
opening to its arguments and answer. While the turn runs it reads "Trabajando 12s…", counted
from his message and redrawn every second. This is T3 Code's work log
(`MessagesTimeline.logic.ts`, `WorkLog.tsx`).

- **Which turns fold.** A stretch of the agent's turns between two of his is split into its
  answer, the last turn when it has text, and its work, the rest. The work folds when any of it
  ran a tool or thought; a stretch of plain messages stays as it is. A stretch whose last turn
  has no text is still working, so all of it is the fold. Code: `chat::items` in
  `crates/hangar-next/src/chat/mod.rs`.
- **The time.** Claude Code writes a `turn_duration` line when a turn ends; its count is used
  when there is one. Otherwise the time runs from his message to the answer's timestamp. A fold
  reads "Trabajando" only while the session's state is working and nothing says the turn
  ended. Code: `Thread::work_ms`, `Thread::work_open`, `chat::clock::duration`.
- **Edits stay in sight.** A closed fold still lists the files its edits changed with `+N −M`;
  a click opens the diff.

### The agent's answer and its action row

The answer is plain text under its fold, with no head line, as T3 Code's
`TimelineAssistantRows`. Under the newest answer, and under any answer the pointer is over, a
quiet row offers "Copiar", "Responder" (puts the whole answer in the box as a markdown quote)
and the answer's time, which reads `14:05` today, `27 nov 14:05` another day and `3 ene 2025
07:00` another year. The row keeps its height when hidden, so the list does not jump. An answer
with no work before it shows how long the turn took beside its time ("· trabajó 4m 5s").
Code: `App::turn_actions`.

His own bubble shows "Editar" under the pointer; see "Editing an earlier message" below.
Under an answer, "Bifurcar" starts a copy of the conversation in a new session; see "Bifurcar
and Push".

Text in any message can be selected across lines and turns and copied with Ctrl+C. A message of 24 lines or more
shows its first 12 and "Mostrar todo (N líneas)"; a code block of more than 20 lines its first
12. Paths open in the code view at their line; resting on a path or a name in code opens a
popover. Code: `chat/select.rs`, `chat/hover.rs`, `chat/markup.rs`.

### Code blocks

A fenced code block has a header, as T3 Code's `MarkdownCodeBlock`: the fence's language on the
left ("rust", "ts", or "texto" for a bare fence), and on the right "Ajustar" and "Copiar".

- **Colours.** The lines are coloured by the editor's own highlighter
  (`hangar_editor::highlight::highlight_text`, tree-sitter) in the editor's theme, so code reads
  the same in the chat and in the code view. Fence names map to the editor's languages
  (`rust`/`rs`, `ts`/`typescript`, `tsx`, `js`, `json`, `html`, `css`, `scss`, `md`, `yaml`,
  `toml`, `py`/`python`, `sh`/`bash`/`zsh`/`shell`); any other is plain text. A block is
  coloured once and kept (400 blocks at most), so a frame only looks its runs up, and a block
  over 60 000 characters stays plain. Code: `crates/hangar-next/src/chat/code.rs`.
- **"Copiar"** puts the whole block on the clipboard, also the lines a long block hides, and
  turns into "✓ Copiado" until another block is copied.
- **"Ajustar"** is lit while long lines wrap, which is how a block starts, as in T3 Code. A
  click turns wrapping off: each line keeps its length and the block scrolls sideways. A
  second click wraps again.

The lines stay selectable across the block and the text around it. Code: `App::code_header`,
`App::code_line` in `app/chat.rs`.

- **Mermaid.** A `mermaid` block adds "Ver como diagrama": the window writes a page with the
  diagram to `<state>/hangar-next/diagrams/` and opens it in the browser, where mermaid's own
  script (from jsDelivr, so it needs the network) draws it. The window has no mermaid renderer
  of its own.
- **Tables** have "Copiar tabla" above them, which copies the cells as plain text, a tab
  between cells and a line per row, so a spreadsheet pastes them into cells.
- **Pictures.** In the picture viewer, "Ampliar" turns the picture into a pan and zoom view (the
  wheel zooms from a quarter to eight times, dragging moves it); "Ajustar a la ventana" fits it
  again. While zoomed a click does not close the viewer; Esc does.

### Visual components: the `hangar` fence

An agent can draw inside its answer instead of describing a picture in words. It writes a fenced
block whose language is `hangar` and whose body is one JSON object with a `type`; the GPU client
draws that object as the component it names, in the chat's palette. For example, an agent that
compares three ways to store sessions writes:

````markdown
```hangar
{"type": "options", "title": "¿Dónde guardamos las sesiones?", "options": [
  {"name": "Postgres", "summary": "Una tabla nueva", "pros": ["Consultas"], "recommended": true},
  {"name": "Redis", "cons": ["Otro servicio que operar"]}]}
```
````

and the answer shows two cards side by side, the first marked "Recomendada".

Every type takes an optional `title`, drawn above it. The types:

| `type`     | Fields | Draws |
| ---------- | ------ | ----- |
| `options`  | `options: [{name, summary?, pros?, cons?, cost?, recommended?}]` | Cards side by side, the recommended one with an accent edge and a badge |
| `stats`    | `items: [{label, value, delta?, tone?}]` | KPI tiles; the delta is coloured by its tone, or by its sign |
| `chart`    | `kind: bar/line/area/pie/donut`, `labels`, `series: [{name, values}]`, `unit?` | A chart with a value axis, its legend, and values on small charts; a pie or donut lists each slice's value and share |
| `flow`     | `direction?: right/down`, `nodes: [{id, label, tone?}]`, `edges: [{from, to, label?}]` | A layered diagram with arrows; it scrolls sideways when wider than the answer |
| `steps`    | `steps: [{label, status: done/doing/todo/failed, detail?}]` | A checklist with a mark per status and "N de M hechos" |
| `timeline` | `events: [{at, label, detail?, tone?}]` | A vertical timeline |
| `callout`  | `tone: info/ok/warn/danger`, `text` | A note tinted by its tone |
| `kv`       | `rows: [[key, value]]` | A key/value card |
| `json`     | `data: <any JSON>` | A tree; the first two levels open, deeper branches open on a click |
| `diff`     | `path?`, `before` and `after`, or `patch` (unified diff text) | Removed and added lines tinted; past 40 lines, "Mostrar todo el diff" |
| `image`    | `path` (local) or `url` (http or https), `caption?` | The picture inside the answer; a click opens it large |
| `tree`     | `paths: []`, `highlight?: []` | A folder tree, highlighted paths lit |
| `progress` | `items: [{label, value, max}]` (`max` defaults to 100) | Progress bars with "value / max · %" |

Tones are `info`, `ok`, `warn` and `danger`, drawn as the accent, the working green, the
attention amber and the danger red of the theme. Numbers may be written as JSON numbers or
strings.

One example per type, as an agent writes them (the fence's opening and closing lines left out):

```json
{"type":"stats","items":[{"label":"Usuarios","value":1200,"delta":"+12%","tone":"ok"},{"label":"Errores","value":3,"delta":"-2"}]}
{"type":"chart","kind":"line","labels":["lun","mar","mié"],"series":[{"name":"p95","values":[120,95,80]}],"unit":"ms"}
{"type":"flow","nodes":[{"id":"a","label":"Pedido"},{"id":"b","label":"Pago","tone":"ok"}],"edges":[{"from":"a","to":"b","label":"paga"}]}
{"type":"steps","steps":[{"label":"Leer el código","status":"done"},{"label":"Escribir tests","status":"doing"}]}
{"type":"timeline","events":[{"at":"10:00","label":"Deploy a staging","tone":"ok"}]}
{"type":"callout","tone":"warn","text":"La migración bloquea la tabla unos segundos."}
{"type":"kv","rows":[["Rama","main"],["PR",42]]}
{"type":"json","data":{"pedido":{"id":7,"items":[1,2]}}}
{"type":"diff","path":"src/a.rs","before":"let x = 1;","after":"let x = 2;"}
{"type":"image","path":"shots/antes.png","caption":"Antes del cambio"}
{"type":"tree","paths":["src/app.rs","src/chat/mod.rs"],"highlight":["src/chat/mod.rs"]}
{"type":"progress","items":[{"label":"Tests","value":30,"max":40}]}
```

- **Fallback.** Invalid JSON, a missing required field, an unknown `type` or `kind`, or nothing
  to draw (an empty list) shows the block as an ordinary code block, its "hangar" header and
  "Copiar" included, so nothing the agent wrote is lost.
- **Limits.** One block cannot stall a frame: at most 12 options, 40 rows of a list, 8 series
  of 200 points, 60 flow nodes and 150 arrows, a JSON tree of 500 rows and 8 levels, 400 lines
  on each side of a diff, 300 tree paths and 600 characters per string. What is cut is counted
  under the component ("3 elementos más no se muestran"); a body over 256 KB stays code.
- **Pictures.** A relative `path` is read against the session's folder. The file is read on a
  worker thread when the block comes into view; a missing file shows "No encontré la imagen" and
  its path. A `url` picture is not downloaded: the component offers to open it in the browser.
- **Cost.** A block is parsed once and kept (400 blocks at most), as coloured code is; folds and
  pictures read are kept beside it. Charts and the flow's arrows draw on a canvas each frame.
- **Clients.** Only the GPU client draws components; the GTK window and the phone page show the
  fence as code.

Code: parsing, limits and layout arithmetic (axis ticks, flow layers by longest path from the
sources with cycles tolerated, the line diff, the folder tree) in
`crates/hangar-chat/src/components.rs`; the widgets in `crates/hangar-next/src/chat/components.rs`,
called from `App::blocks_drawn` in `app/chat.rs`.

### The cards at the end: captures and pull request

After the last message come up to two cards, the ones the phone app shows. The first counts the
captures and videos the agent named, with a small picture of the newest one; a click opens it. The
second has the pull request's number, state and title, the lines the branch changes, and its
checks; a click opens the review of the branch. A conversation with neither has no cards.

`app/chat_work.rs` reads the files and the branch's totals on a thread of their own, at most every
20 seconds while the conversation changes. The cards have a fixed height, so reading them again
never moves the text.

### What Claude Code waits on: permissions, questions and plans

When Claude Code stops to ask him something in its terminal, the chat answers it without
switching to the terminal, as T3 Code's pending approval row and its question panel do. Three
things must agree before anything shows: the session's state is "te necesita", the newest tool
call in the transcript has no answer yet, and the terminal's screen shows a numbered list
("❯ 1. Yes", "2. …"). A tool that is merely slow has no answer either, which is why the state
and the screen are both checked. Code: `crates/hangar-next/src/chat/prompt.rs` (reading),
`crates/hangar-next/src/chat/panels.rs` (drawing).

- **A permission** ("Bash", "Edit" and any other tool): a row above the box reads "Pide
  permiso" with the call ("Bash(cargo test)") and the terminal's question, and three buttons:
  "Permitir", "Permitir en esta sesión" and "Rechazar". Each button is found by the words of
  the terminal's choices, not by position: "Yes" is Permitir, "Yes, and don't ask again…" or
  "Yes, allow all edits during this session" is Permitir en esta sesión, "No, and tell Claude
  what to do differently" is Rechazar. A button whose choice the screen does not offer is not
  shown.
- **A question** (`AskUserQuestion`): a panel "Te pregunta" with the question and each option,
  its number and its description. A click picks it; with the box empty, the option's number
  on the keyboard picks it too.
- **A plan** (`ExitPlanMode`): a panel "Plan propuesto" with the plan, "Aprobar el plan" and
  "Seguir planeando". Approving picks "Yes, and manually approve edits", so Claude Code still
  asks before each edit; auto-accepting edits stays a choice of the terminal.

**What a click sends.** The choice's number, the key Claude Code's list takes, typed into the
terminal. Right before sending, the screen is read again: when it no longer offers that number
with the same words (the prompt changed or went away), nothing is sent and the box says "La
terminal ya no muestra esa pregunta: no mandé nada".

### The agent's task list and plans in the conversation

- **Tasks.** The agent's newest `TodoWrite` is its task list as it stands. The right rail pins
  it first, as "Tareas del agente · 1/3", with each task done (✓), running (▶, in the words
  of what it is doing, such as "Cambiando el filtro") or waiting (○), as T3 Code's thread
  tasks. Inside an open work fold, each `TodoWrite` call shows its list as a card under its
  row. Code: `crates/hangar-next/src/chat/todos.rs`, `App::todo_card`.
- **Plans.** An `ExitPlanMode` call inside an open fold shows its plan as a card, "Plan
  propuesto". While Claude Code waits for it, the panel above the box approves it.

### "Ir al final" while he reads further up

When he scrolls more than 160 px up from the end, a pill "↓ Ir al final" floats at the bottom
of the list, with the messages that arrived since he left the end ("↓ Ir al final · 2 nuevos").
Only his messages and the agent's messages with words count, not tool calls. A click goes back
to the end, which follows the conversation again, and the pill goes. This is T3 Code's
`useTimelineFollow`. Code: `App::end_pill`, `ChatSession::left_end`.

The list, its rails and the pill are always the same three layers of one `stack`, with an empty
space when the rails or the pill are hidden, and the search bar and breadcrumb keep empty slots
too. Wrapping the list only once the pill appeared rebuilt the scrollable's state, so each notch
up snapped back to the end (`ui_tests_scroll`). The pill shows past 160 px and goes only
within 60 px of the end, so a list resting near the line does not blink it.

The list draws one row per turn, the turn itself near the viewport and an empty space of its
height elsewhere, after a head row that is empty when there is nothing to say. Each turn keeps
its place among the column's children, and with it its widgets' state: merged spaces moved
every row whenever a turn came or went, so each took its neighbour's state and was measured and
laid out again in the middle of a scroll.

### What he reads stays still

At the end, the list follows the conversation: a new turn shows at the bottom. Away from the
end, nothing moves under him. The list counts its offset from the end, so a turn that arrives,
a subagent's card that grows when it finishes, or the last answer that folds when another turn
follows it would push everything he reads up or down by its height. Each scroll keeps the turn
at the top of the list and the height from its top to the end; when the turns or their heights
change, the list scrolls by the difference, so that turn stays where it was on screen. Turns
loaded above him need nothing, since they do not change the distance to the end. A jump (the
pill, a search hit, opening another conversation, sending) drops the kept turn until the list
reports where it landed. Code: `ChatSession::place`, `App::chat_keep_places`.

### Scrolling glides

A wheel notch (3 lines, 180 px) glides over 150 ms, eased out, instead of jumping: the first
frame's share moves at once and the rest one frame at a time, and quick notches add up and go
faster. Touchpad pixels move the list 1:1, and Shift or Ctrl with the wheel go through as they
were. Frames are asked for only while a glide moves. Code: `chat::smooth::Smooth`,
`scroll::Glide`.

### Errors: failed requests and usage limits

When the newest turn is Claude Code saying the request failed, a row above the box says so in
red, as T3 Code's error banner:

- "Falló el pedido a la API" with the error's own message: for `API Error: 529
  {"error":{"message":"Overloaded"}}` it reads "529 · Overloaded".
- "Llegaste al límite de uso" with when it resets: "Se renueva: 3pm" from "5-hour limit
  reached ∙ resets 3pm", or the clock time in the window's zone from Claude Code's
  `usage limit reached|<seconds>` form. Without a time it says Claude Code did not say.

"Reintentar" sends his last message again, the same way the box sends. The row is hidden while
the session works. Code: `crates/hangar-next/src/chat/failure.rs`, `App::failure_row`.

### The box: his earlier prompts, drafts set aside

- **Up in the empty box** brings back his previous message, newest first; Up again goes
  further back, Down comes forward and, past the newest, empties the box. Typing ends the walk,
  and with words typed the arrows move the cursor as usual. As T3 Code's prompt history. Code:
  `crates/hangar-next/src/chat/history.rs`.
- **"⤓" (Guardar borrador)** beside the box, while it holds words, sets them aside and empties
  the box. "Borradores N" opens the list of drafts set aside, newest first; a click takes one
  back into the box (and sets aside what the box held, if anything). They are kept per session
  in `<state>/hangar-next/chat-stash/<session id>.json`, so they outlive the window. As T3
  Code's composer stash.
- **The sliders icon ("Modelo" in its tooltip)** in the box opens two rows of choices, as T3 Code's model and effort
  pickers: Opus, Sonnet, Haiku send `/model opus` (and so on), Bajo, Medio, Alto, Máximo send
  `/effort low`, `medium`, `high`, `max`, the way the box sends a message.
- **The context meter.** Beside the box, a 44 px bar with the percent of the context window the
  conversation holds, from the chips of the session header (the status line, or the
  transcript's last usage). It turns amber from 70% and red from 90%, when Claude Code will
  compact soon; the pointer on it gives "contexto 42% · 84k de 200k". Code: `App::context_meter`.

### Editing an earlier message

"Editar" under one of his messages puts its words in the box, and the note above it says that
sending goes back to that point. Sending then drives Claude Code's `/rewind` in the terminal,
each step checked against the screen before its keys go:

1. "/rewind" is typed and submitted.
2. In the list of his messages the terminal draws, the row with his message's first line is
   found and the arrows walk the pointer (❯) to it, then Enter.
3. When Claude Code asks what to restore, only "Restore conversation" is picked: the code on
   disk is left as it is.
4. The words Claude Code puts back in its prompt are cleared, and the edited message is sent.

A step whose screen does not show what it expects stops there, leaves the terminal as it is,
puts the edited words back in the box and says why. Code: `App::chat_rewind_step`. This is T3
Code's rewind; there it runs in its own engine, here through the terminal, so it depends on
`/rewind`'s screens staying as they are.

### Bifurcar and Push

- **"Bifurcar"** under an answer opens a new session in the same folder that resumes this
  conversation as a copy: `claude --resume <id> --fork-session --session-id <new id>`. The copy
  goes on on its own and the original stays as it was, as T3 Code's fork. The daemon starts it
  (`hangar_proto::ClientMessage::Fork`, `Daemon::fork`), named after the session with
  "(bifurcada)", and the window puts it on screen when the daemon lists it.
- **"Push"** in the right rail's branch block runs `git push` of the worktree's branch off the
  window's thread; a branch with no upstream is pushed as `git push -u origin HEAD`. Git never
  prompts (no password or host question): a push that would need one fails with git's words.
  The result shows under it ("✓ 5d7e5c8..b70a4bb  main -> main", "✗ …") and the branch's
  "adelante" count is read again. Code: `crates/hangar-next/src/chat/push.rs`.

### "Nuevo desde tu última visita"

The newest turn he saw of each conversation is kept in
`<state>/hangar-next/chat-seen/<Claude Code id>` whenever the conversation is on screen. The
next time it opens, a line "Nuevo desde tu última visita" goes above the first turn after that
one, as T3 Code's visit watermark; with nothing new there is no line.

### A minimized window reads nothing

While the window is minimized, every conversation's reading thread is paused: it reads no
transcript, lets its file watcher go and polls nothing. When the window comes back it reads
only what was appended meanwhile, so folds, open diffs and previews stay as they were (letting
the subscription go instead would start the conversation over). Code: `Request::Pause` in
`crates/hangar-next/src/chat/worker.rs`, `App::chat_pause`.

### Harness rows

What Claude Code itself writes under his role (task notifications, his slash and shell
commands, interruptions, compaction, system messages) shows as one compact row each, never as
his bubble. Code: `crates/hangar-chat/src/harness.rs`, `App::harness_view`.

### Sending: the box and the optimistic message

The box types what he wrote into the session's terminal and submits it a moment later (Claude
Code reads a burst as a paste). What he sent shows at once at the end of the list as his
bubble, dimmed, with "enviando…" under it, as T3 Code's optimistic messages. It goes away when
the transcript shows a message of his with the same text after the turn that was newest when he
sent it, when Claude Code queues it ("En cola" chips above the box), or after two minutes, for a
message Claude Code takes as a keypress and never writes as his. Code: `App::chat_say`,
`ChatSession::settle_sending`, `App::sending_view`.

The empty box is one line, "Escribí lo que quieras · / comandos", with its buttons inside it
on the same row: "/" opens the list of commands and skills, the paperclip attaches a file
(Ctrl+V a picture), the microphone dictates and the sliders pick the model on the left; the
context meter, the tall box, "⌨" (the keys for the agent: Esc, Enter solo, ⇧Tab, arrows,
Ctrl+C) and "Enviar" on the right. It grows a line at a time as he types, up to 280 px, the
buttons staying on its last line. In a reading column under 560 px the box takes its own line
over the buttons. Code: `App::composer`, `chat/slash.rs`, `chat/attach.rs`.

### The rails

When each side of the column has room for 240 px, the rails sit over the list's empty sides,
at most 300 px each; the list stays underneath, so the wheel between them still scrolls it.

- **Left, "Tus mensajes" (the outline).** The first line of each of his messages; a click
  scrolls to it, and the one at the top of the view is marked.
- **Right, "En esta conversación".** First the worktree's branch, "Cambios vs origin: 3
  adelante · 0 atrás de main · 2 archivos sin commit" (read with `git` off the window's thread
  at most every 30 s, the way the context panel reads it) and "Abrir en VS Code". Then the
  files the conversation changed with their counts, its background tasks and its links. T3
  Code's `GitActionsControl` shows the same branch and changes.

Each section folds to its title. "▥" in the session header hides both rails, saved as
`"chat": {"hide_rails": true}`; on a pane too narrow for them it opens "En esta conversación"
as a 280 px panel. Code: `app/chat_side.rs`, `chat/side.rs`.

### The "Subagentes" sidebar

He asked to see what each subagent is doing without opening them one by one: "que con un
boton se abran en un sidebar a la derecha y ver el estado de cada uno ... algo similar a como se
ven los chats a la izquierda". The sparkles button in the session header (leader `j`) opens a
300 px sidebar on the right of the conversation with one card per subagent, running ones first,
then the newest. A card is laid out as a session card on the left: the state's dot and edge in
the state colours (working, done, or danger for one that failed or was stopped), the type as a
chip (`Explore`, `Plan`, a custom agent's name), the name as its title, and then:

- the time: "trabajando 3 min" while it runs, "terminó en 12 min" from its first transcript
  line to its last once it ended, or "falló tras 2 min";
- what it does now: its newest tool call in one line (`Bash · cargo test -p hangar-next`,
  `Read · app/chat.rs`, `Grep · card_view`), or the first line of its newest text; for an
  ended one, the first line of its report;
- how many tools it ran.

The name is the `name` input of the parent's `Agent` call when the loaded turns hold that call,
else the meta file's description, which then shows under it. A click opens the subagent's
conversation in place of the session's, and the breadcrumb above it says "Explore · mapper",
the same type and name. Background commands follow in "Comandos en segundo plano"; a click
opens their output. With no subagents it says "Esta sesión no lanzó subagentes.".

The data comes from the session's reader thread, which already rereads the subagents folder
every 2 s: it now also reads each subagent's transcript, again only when its size or time
changed, with `hangar_chat::subagents::activity`. Nothing is read on the window's thread. Code:
`app/subagents.rs`, `chat/worker.rs`, `crates/hangar-chat/src/subagents.rs`.

### The minimap, the media panel and the footer row

- **Minimap.** A 10 px strip at the list's right edge, one mark per row (a work fold is one
  row), his messages in the accent colour, failures in red; a click jumps there.
- **Media panel.** "🖼" opens a 300 px panel with the conversation's screenshots in groups, its
  videos, documents and paths; pictures open in a viewer walked with the arrows. Code:
  `app/media.rs`, `crates/hangar-chat/src/media.rs`.
- **Footer row.** The running background tasks as chips, on one thin row, gone when there
  are none. The agent's last "📍 Estado" and "⏭️ Te necesito para" lines join it only while
  the list is scrolled away from the end, when the answer that says them is out of view.

### Starting states

Before Claude Code has written a transcript, the conversation says "Iniciando Claude Code…".
After 10 s it says "Claude Code espera en la terminal", since it is usually asking there to log
in, trust the folder or pick an account, with "Ver la terminal" to switch to it, as T3 Code's
starting state (`ProviderStartingIcon`). Under it stays the note the list had for the case,
such as that the session has not reported its Claude Code id yet. Code: `App::starting_view`.

## Keys

| Keys                       | Action                                                     |
| -------------------------- | ---------------------------------------------------------- |
| `Ctrl+2` / `Ctrl+1`        | Chat mode, or the terminal (the header's switch)           |
| `Ctrl+Shift+H`             | Between the conversation and the terminal                  |
| `Enter` / `Shift+Enter`    | Send, or a new line in the box                             |
| `Esc` in the box           | Interrupt the agent                                        |
| `Up` / `Down`, empty box   | His earlier prompts, newest first                          |
| `1`…`9`, empty box         | Pick an option of a question Claude Code waits on          |
| `Ctrl+F`                   | Find in the conversation; a hit opens the folds holding it |
| `Alt+Up` / `Alt+Down`      | Previous or next message of his                            |
| `Ctrl+E`                   | Fold the turn under the pointer, or open it again          |
| `Ctrl+C`                   | Copy what is selected                                      |
| `End`, header `⇣`          | Back to the end, following it                              |
| `←` / `→` or `Space`       | In the picture viewer: the one before, the next            |

## How the conversation reaches the window

1. **The transcript.** Claude Code appends one JSON line per event to
   `~/.claude/projects/<folder>/<session id>.jsonl`. The daemon learns each session's id from
   Claude Code and passes the transcript's path to the window.
2. **The follower.** `crates/hangar-chat` (no GUI) reads the transcript's last 80 turns,
   then only the bytes appended since, and turns lines into `View`s identified by their byte
   offset. Each update names the turns added, changed (a tool's answer arrived) and dropped, so
   the window redraws only those. It keeps at most 400 turns and pages older ones back in when
   the list nears its top.
3. **The worker.** `crates/hangar-next/src/chat/worker.rs` runs one thread per conversation on
   screen: it polls the transcript every 150 ms (an idle poll is one `stat`), and the
   subagents, background commands and status line every 2 s.
4. **The thread.** `chat::Thread` in `crates/hangar-next/src/chat/mod.rs` holds what one
   conversation shows and works out its rows (`items`) once per change; the list draws only
   the rows near the viewport, with measured or estimated heights (`chat/list.rs`).

## Where it differs from T3 Code, and why

- **Fork and approvals go through Claude Code itself.** T3 Code drives its agents through
  their APIs; Hangar keeps Claude Code's real terminal, so a fork is a new session started with
  `--fork-session`, and permissions, questions, plans and `/rewind` are answered with the keys
  the terminal offers, read from its screen first.
- **No "@" file picker.** T3 Code's composer completes files after "@". The box sends text to
  Claude Code, which reads "@path" itself on submit, but Hangar offers no picker, so the
  placeholder names only "/" and Ctrl+V.
- **The bubble's width is estimated** from character counts, since the selectable text inside
  it cannot shrink to its content.
- **Intermediate messages fold with the work.** As in T3 Code, what the agent said between
  tool calls is inside the fold; only the last message of the turn shows open.

## What is not done

- The "Revisión" view that a turn's total of edits was meant to open.
- Compact density does not put tool rows and notifications on one line each.
- Selection does not reach tool rows, notification rows or previews.
- Video plays in the system's player, with no poster frame.

# Appendix: how chat mode got here

The sections below record the measurements and design rounds that led to the chat mode above.
They describe the state at the time they were written, so some details (the head lines, "trabajó
4 min" under each turn, the runs of tool-only turns) have since changed.

## How the GTK view read conversations before hangar-chat

A transcript is a file Claude Code appends to, one JSON object per line:
`~/.claude/projects/<working directory with slashes as dashes>/<session id>.jsonl`, or the same
under another account's folder, such as `~/.claude-work`. Each line is something the user
typed, something the agent said, a tool call, a tool's answer, or bookkeeping (request blobs,
modes, snapshots).

The GTK view (`src/chatview.rs`) works like this:

- **Every 500 ms** the window's tick (`TICK` in `src/app.rs:47`) calls `refresh_chat`
  (`src/app.rs:1959`), which stats the transcript and, when its modification time moved, calls
  `ChatView::read` (`src/chatview.rs:632`).
- **Each read starts over.** `read` runs `chat::read(path, 80)` on a worker thread
  (`src/chatview.rs:644`). That reads the last 2 MB of the file, widening to 32 MB when 2 MB do
  not hold 80 turns, and parses every line into a `serde_json::Value`
  (`crates/hangar-core/src/chat.rs:133-196`), including request blobs and base64 screenshots.
- **The widgets are compared by position.** `apply` (`src/chatview.rs:672`) computes a
  signature per turn, `mark(at, turn)`, whose first field is the turn's index in the list of 80
  (`src/chatview.rs:1033`). It keeps the widgets whose signatures match from the top and
  rebuilds everything after the first mismatch.
- **That comparison breaks once a session has more than 80 turns.** A new turn pushes the
  oldest one out of the 80, so the turn at index 0 is a different turn, its timestamp differs,
  and the first mismatch is at index 0: all 80 messages are rebuilt, each one a box of labels,
  grids and source views built by `blocks` (`src/chatview.rs:882`) from `md::blocks`, on the UI
  thread.
- **Markdown is parsed on the UI thread** during that rebuild (`md::blocks` inside
  `blocks`, `src/chatview.rs:884`), and so are the picture checks: `pictures` stats every word
  that ends in `.png` (`src/chatview.rs:765-786`).
- **Tool calls are already closed** into one row per turn, "3 herramientas · 1 pensamiento"
  (`src/chatview.rs:789`), with each call opening to its arguments and answer. That part is
  good and stays.

## Measurements

Measured on copies of three of the user's real transcripts (5 MB, 64 MB, 180 MB) in a scratch
folder, with `cargo run --release -p hangar-chat --example bench -- <folder>`. Time is wall
clock on this Windows machine with other sessions running; memory is the most the step held at
once, counted by an allocator wrapper in the bench. "Before" is exactly what the GTK view runs
today; "after" is `hangar_chat::Follower`.

**Opening the view at the end** (80 turns asked for; the follower returns at least 80):

| Transcript | Before, first read | Before, same read again | After, `Follower::open` |
| ---------- | ------------------ | ----------------------- | ----------------------- |
| 5 MB       | 8.5 ms, 4 MB       | 8.2 ms                  | 14.2 ms, 8 MB           |
| 64 MB      | 26.0 ms, 16 MB     | 27.3 ms                 | 10.1 ms, 8 MB           |
| 180 MB     | 24.2 ms, 16 MB     | 34.9 ms                 | 7.5 ms, 8 MB            |

On a cold file cache the first "before" read measured 220 to 400 ms in earlier runs; the
follower was 13 to 21 ms in the same runs. The 5 MB file is slower after because its 256 KB
first window holds too few turns and widens to the whole file.

**Following the agent: one transcript line appended, 400 times**, each reader replaying on
its own copy of the file. "Widgets" is how many turn widgets the UI would build over the 400
updates: for "before", the turns `ChatView::apply` rebuilds by its signature comparison; for
"after", the turns the `Update`s name.

| Transcript | Before, per line | After, per line | Widgets before | Widgets after |
| ---------- | ---------------- | --------------- | -------------- | ------------- |
| 5 MB       | 9.7 ms warm      | 0.20 to 0.28 ms | 2,900          | 56 to 68      |
| 64 MB      | 25.5 ms warm     | 0.15 to 0.18 ms | 2,258          | 46 to 53      |
| 180 MB     | 25.1 ms warm     | 0.15 to 0.19 ms | 3,058          | 55 to 63      |

Both time columns are warm: "before" is the same read repeated, and "after" comes from runs
where the follower polled right after the old reader had already opened the file. The stall
described next is left out of both.

The widget count is the larger cost: about 2,900 rebuilt turns, each a box of labels, grids
and source views built on the UI thread, against one per new turn. Over these 400 lines the
view changed 46 to 63 times, so today each change rebuilds about 50 turns on average and up to
all 80.

**A stall that is not ours.** On this machine the first open of a file just after it was
written costs 350 to 500 ms for both readers (394 to 497 ms before, 348 to 462 ms after, when
each replays on its own copy); a second read with nothing written between costs the warm
numbers above. It looks like the antivirus scanning the file it just saw change, which is not
verified. It happens on the worker thread, not the UI thread, but it delays every new turn by
that much. The reader now keeps its file handle open between polls, and on the 5 MB copy the
same replay measured **0.04 ms per line for the follower against 332 ms for today's reader**,
each on its own copy. Rust opens files on Windows with delete sharing, so a held handle does
not stop Claude Code from writing, renaming or deleting the transcript.

**The whole history** (for search over everything, and the parity check):

| Transcript | `chat::parse` | `Conversation::parse` | Same turns |
| ---------- | ------------- | --------------------- | ---------- |
| 5 MB       | 12.8 ms       | 5.8 ms                | yes        |
| 64 MB      | 48.0 ms       | 34.4 ms               | yes        |
| 180 MB     | 667.7 ms      | 54.9 ms               | yes        |

Paging back 80 older turns with `Follower::older` costs 5 to 7 ms on the two large files.
An idle poll, when nothing was written, costs 0.04 to 0.07 ms.

## What we want

- **Open instantly, at the end.** The first paint shows the newest turns, read from the end of
  the file, in under 20 ms on any transcript.
- **Follow live by reading only what was appended.** An update costs reading the new bytes and
  parsing the new lines, and it names exactly which turns are new and which changed, so the UI
  builds one widget for one new turn.
- **Lazy older history.** Scrolling to the top pages in the previous screen of turns. While
  following the end for hours, the loaded window stays bounded and what falls off the top can
  be paged back in.
- **Tool calls closed, with a better one-line summary.** "3 herramientas · 1 pensamiento ·
  1 falló", plus the last call's own line (`Bash(cargo test)`) and whether a call is still
  waiting for its answer, so a running turn shows what it is doing without opening it.
- **Images never copied.** A pasted screenshot is a base64 string inside a transcript line,
  often over a megabyte. The engine records where the image is and its size; the client loads
  it when the turn scrolls into view.
- **The send box stays fast.** The box, the "/" commands list, the clip, Ctrl+V for images, the
  key row and the microphone with local dictation are untouched by this work; they do not wait
  on transcript reads because reads never run on the UI thread.
- **Jump between his messages.** The turns he wrote are the landmarks of a long session.
- **Search in the conversation.** Over the loaded turns, including tool lines and answers;
  "load all" pages the rest in first.
- **The footer surfaced.** The agent's "⏭️ Te necesito para" line from the last reply, read
  with the existing rules in `hangar_core::chat::last_need`, travels with every update so the
  view can pin it above the box.

### Keyboard paths

These are proposals for the clients; none exists today except Ctrl+Shift+H.

| Keys             | Action                                                      |
| ---------------- | ----------------------------------------------------------- |
| Ctrl+Shift+H     | Toggle the conversation tab (today)                         |
| Alt+Up / Alt+Down | Previous or next message he wrote                          |
| Ctrl+F           | Search in the conversation; Enter and Shift+Enter move      |
| End              | Back to the end, and follow it again                        |
| Home             | Page in older turns until the first one                     |
| Ctrl+E           | Open or close the tool calls of the turn under the cursor   |
| Esc              | Close search; in the box it stays "Interrumpir al agente"   |

## How other agent chat views do it

- **Devin** rebuilt its chat renderer for sessions with over 100,000 events: load only the
  newest events and fetch older ones while scrolling up, render only what is on screen with
  placeholders that keep the scroll height, and correct the scroll position against the topmost
  visible row when rows above it render. They report 70% faster loads and 86% less layout shift.
  [devin.ai/blog/rebuilding-devins-chat-renderer](https://devin.ai/blog/rebuilding-devins-chat-renderer)
- **T3 Code** found that reopening a thread replayed every event and published one UI state per
  event, so the cost grew with the square of the backlog; batching a replay into one state
  update took a 2,000 delta replay from about 212 s to 8 s. They also moved the timeline
  derivation out of the view into a pure module so it can be profiled alone.
  [pingdotgg/t3code#4605](https://github.com/pingdotgg/t3code/pull/4605), and a later change
  made only the rows that depend on the working state re-render
  ([#2498](https://github.com/pingdotgg/t3code/pull/2498)).
- **Zed's agent panel** draws a thread with gpui's `list`, which lays out only the items in the
  viewport plus an overdraw margin, caches each item's height, follows the end when aligned to
  the bottom, and takes `splice(range, count)` to say which items changed.
  [gpui list.rs](https://docs.rs/crate/gpui/0.2.2/source/src/elements/list.rs),
  [Zed thread_view.rs](https://git.secluded.site/zed/blob/v0.227.1/crates/agent_ui/src/connection_view/thread_view.rs?raw=1)
- **Warp** shows a terminal session as a list of blocks, one per command, drawn on the GPU;
  blocks off screen keep their text but drop their rendered glyphs.
  [warp.dev/blog/how-warp-works](https://www.warp.dev/blog/how-warp-works),
  [the block model](https://www.warp.dev/blog/block-model-behind-warps-agentic-development-environment)

The common pattern, which we follow: a model outside the view that is updated incrementally,
updates that name what changed instead of a new full list, newest content first, and older
content on demand.

## Architecture

### `crates/hangar-chat`

GTK-free, no new third-party crates (it uses `serde` and `serde_json`, already in the
workspace, with `serde_json`'s `raw_value` feature).

| Module   | What it does                                                                 |
| -------- | ---------------------------------------------------------------------------- |
| `reader` | `TranscriptReader`: opens at the last N bytes, starting at a line boundary; `poll` reads only the appended bytes and holds back a half-written last line; `older` pages backwards, whole lines only; reports `Reset` when the file shrank or was replaced |
| `model`  | `Conversation`: lines to turns, the same turns `hangar_core::chat::parse` gives (tested line for line and on the real transcripts). Each turn's id is the byte offset of its line, which never changes. A tool answer that arrives later is filed on its call and reported as an update of that turn; an answer whose call is not loaded yet waits until that page arrives |
| `window` | `Follower`: what a client drives from a worker thread. `open(path, cwd, want, keep)`, `poll()`, `older(want)`. Each returns an `Update` with `reset`, `dropped`, `prepended`, `updated`, `appended`, `need` and `at_start`. Each `View` carries the turn, its markdown already parsed into blocks, its `StepsLine` and the pictures that exist in the worktree |
| `tasks`  | `subagents_of` lists a session's subagents from `<session id>/subagents/`; `background_in` reads a background command from a tool answer (see (b) below) |
| `md`     | The markdown-to-blocks parser, copied from `src/md.rs` so it runs on the worker; `src/md.rs` should re-export it |

Why the parse is faster than `chat::parse`, with the same output:

- **Bookkeeping lines are skipped unparsed.** A line that starts with `{"type":"` and a type
  that is not `user` or `assistant` cannot be a turn. On the 64 MB transcript the 271 request
  blob lines alone are 15.6 MB. The exception is a blob that contains `"tool_result"`: blobs
  echo the tool answers they sent, `chat::parse` files that copy over the message line's, and
  the model does the same so both readers agree (this was a parity break found on the 180 MB
  transcript, where 385 blobs echo answers).
- **Lines are parsed into borrowed fields.** `serde_json::Value` copies every string; the typed
  parse borrows from the line and steps over image data and tool contents as raw JSON slices.

What it reuses instead of copying: the transcript lookup in both profiles
(`hangar_core::chat::transcript`, re-exported), the `Turn`, `Step`, `Tool` and `Need` types, and
the footer rules (`chat::last_need`). The turn rules themselves (which user lines are machine
prompts, how a tool call is summarised, the clip lengths) mirror the private ones in
`hangar_core::chat`, and the parity tests fail if the two drift.

### How a client uses it

```text
worker thread                         UI thread
-------------                         ---------
Follower::open(path, cwd, 80, 400) -> Update{reset, appended}  build 80 widgets
every tick: follower.poll()        -> Update{appended: [1]}     append 1 widget
                                      Update{updated: [id]}     replace that widget
scrolled to top: older(40)         -> Update{prepended: [..]}   insert at top, keep anchor
```

The GTK client keeps a `HashMap<TurnId, Widget>` instead of today's list of signatures, so the
index shift that rebuilds 80 widgets cannot happen. The GPU client feeds the same updates to a
virtualized list with `splice`, the way Zed's `ListState` takes them.

### Migration steps for the client owners

These touch files other agents own, so they are listed, not done here:

1. `src/md.rs` becomes `pub use hangar_chat::md::*;` and `src/chatview.rs` drives a `Follower`
   from `gio::spawn_blocking`, applying `Update`s by turn id.
2. `hangar-next` builds its conversation view on `Follower` and a virtualized list.
3. The phone server's `chat::read` calls can move to a `Follower` per watched session, which
   turns its polls into appends too.

### Should the daemon own transcript following?

Yes, as the next step after both clients use the crate. The daemon already owns every session
(`docs/daemon.md`); one `Follower` per session there means a transcript is read once however
many clients watch it, the phone gets the same `Update`s over the socket, and a client that
attaches mid-session gets a snapshot (the last `Update` with `reset`) followed by live updates.
It needs the daemon to learn each session's Claude Code session id, which today only the GTK
window knows (`docs/daemon.md`, "not carried to the daemon yet"). Until then each client runs
its own `Follower`, which is already incremental, so the cost of doing it twice is small.

## Chat mode he can switch to for good

The user wants to work from the conversation view the way T3 Code's chat works, while Claude Code
keeps running in its real terminal underneath, so nothing is lost: the terminal tab, the key
row, the microphone and dictation all stay. Five additions decide whether that is comfortable.
Each one below says what is feasible, which data it comes from, and the plan. Items (a) and (b)
are ready in `crates/hangar-chat`; the rest are later tasks.

### What the box and the list of hangar-next's chat mode do (T13b)

- **"/" list.** Typing `/` in the box, or the `/` button, lists Claude Code's own commands and
  the session profile's commands (`commands/**/*.md`, folders joined with `:`), skills
  (`skills/<name>/SKILL.md`, except `user-invocable: false`), the enabled plugins' commands and
  skills as `<plugin>:<name>` (from `plugins/installed_plugins.json` and `settings.json`), and
  the project's `.claude/commands` and `.claude/skills`. The profile is the one the session's
  transcript lives in; without a transcript, every `~/.claude*` folder. Read once per session
  on a worker thread, never written. Arrows move, Tab or Enter completes, Esc closes.
- **Clip, Ctrl+V and drops.** The clip opens the system's file dialog (PowerShell's
  `OpenFileDialog` on Windows, `zenity` on Linux) and copies the file into
  `<state>/phone-images` or `<state>/phone-uploads`. Ctrl+V with a picture on the clipboard (the
  PNG a screenshot tool leaves, else the bitmap, on Windows; `wl-paste` or `xclip` on Linux) saves
  it to `<state>/clips/<ms>.png`; files copied in Explorer (the clipboard's file list) or the Linux
  file manager (`text/uri-list`) and files dropped on the window are copied like picked ones;
  anything else pastes text. Each copy waits above the box as a chip, a thumbnail for a picture
  and the name for any other file, with "×" to take it out. Enter types his words, then pastes
  the copies the way T3 Code hands attachments to Claude Code in a terminal: one bracketed paste
  of the quoted picture paths, which Claude Code shows as `[Image #N]`, and one of `@"path"`
  mentions for the rest (a PDF, a text file), which Claude Code reads when the message goes.
  Claude Code (2.1.332, tried in a ConPTY) only does this for a bracketed paste: the same path
  typed key by key stays text. A message of only attachments is sent too, and its "enviando…"
  bubble lists them as "📎 name". Code: `ChatSession::staged`, `App::chat_say`,
  `terminal/paste.rs`.
- **Paths at their line.** A path the agent writes as `src/a.rs:12:4` opens in VS Code at that
  line and column (`code --goto`); without a line, or when VS Code does not start, the system's
  own program opens the file.
- **Turn times** are in the system's time zone, with its daylight saving rules: `14:05` today,
  `27 nov 14:05` another day.
- **Runs of tool calls.** Two or more turns in a row in which the agent only ran tools are one
  row, `8 herramientas · Bash ×6 · Read ×2`, that opens into the turns; a search hit inside a
  run opens it.
- **Microphone.** Drawn dimmed while the engine is missing, its tooltip naming the two files it
  looks for (`whisper-cli` and the `ggml-small.bin` model under `~/.local/share/hangar/voz`, or
  `voice.binary` and `voice.model` in `config.json`).

### (a) Turns in real time, as Claude Code writes them

**Feasible now.** Claude Code appends a transcript line as each block of a reply finishes: a
thought, a text, a tool call, and later that call's answer. It does not stream characters into
the file, so "real time" means block by block, which is what the terminal shows too.

**Data:** the transcript, followed by `Follower::poll`. An idle poll costs 0.04 to 0.07 ms, and a
poll after a write reads only the new bytes through the handle it holds (0.04 ms on the 5 MB
copy, with no post-write stall), so the poll can run every 100 to 200 ms instead of riding the
500 ms window tick. A turn whose call has no answer yet carries
`StepsLine::waiting`, which is what a "running" row shows.

**Plan (T13):** each client runs one `Follower` per visible conversation on a worker thread at
150 ms and sends non-empty `Update`s to the UI thread; later the daemon does this once per
session (see "Should the daemon own transcript following?").

**From the first prompt, as T3 Code does.** T3 Code shows a conversation the moment it starts
because it chooses the session id itself (`claude --session-id <uuid>`) and tails
`<id>.jsonl` from its first line. Hangar now does the same: hangard (and the GTK window when it
runs without the daemon) generates a UUID v4 for every new Claude Code session, stores it in
the pane's `claude_session` at once and starts `claude --session-id <uuid> || claude`. The
daemon's session list carries that id, so hangar-next starts its reader as soon as the chat
is turned on, without waiting for the session-id hook (which runs at the first prompt and
still reports every later id, so `/clear` keeps working). Before the file exists the view
says "Esperando a Claude Code…" instead of an error, and the reader checks each place the file
can appear (the `projects` folder of every account `~/.claude-accounts.json` names) with one
`stat` each every 150 ms; every 10 s it also searches every project folder, for a session
that moved worktrees.

**What a poll costs.** Once the file exists, the reader watches the transcript's folder
(`notify`: ReadDirectoryChangesW on Windows, inotify on Linux), so a written line wakes it at
once; a 500 ms poll stays as a safety net, since Windows can drop the event of the last write.
Only conversations on screen in chat mode have a reader (`chat_watches` skips the rest).
An idle poll is one `metadata` call on the transcript and nothing else: no read, no parse,
and no allocation on Linux; on Windows std turns the path into UTF-16 for the call, one small
allocation. Measured on Windows in a debug build (`cargo test -p hangar-next idle_poll_cost --
--ignored --nocapture`, 8 transcripts of 200 lines, 2,000 rounds), on 2026-11-28:

| What | Before (poll every 150 ms) | Now (watcher, 500 ms safety poll) |
| ---- | -------------------------- | --------------------------------- |
| One idle poll | 0.023 ms | 0.023 ms |
| Wake-ups per open chat with nothing written | 6.7 per second | 2 per second |
| CPU for 8 open chats with nothing written | 1.1 ms per second | 0.4 ms per second |
| A written line reaching the window | 75 ms on average, 150 ms at worst | 0.2 to 0.3 ms (500 ms if the event is lost) |

Every 2 s the reader also rereads the subagents folder and the status line, as before. The
watcher and the `--session-id` start are portable code; the Linux path (inotify) was not run
on Linux yet.

### (b) Background tasks and subagents, each with its own conversation

**Feasible now; the crate already reads both.**

- **Where subagents are written.** Next to the session's transcript, in a folder named after
  the session id: `<project folder>/<session id>/subagents/agent-<agent id>.jsonl`, plus
  `agent-<agent id>.meta.json`. Seen on a copy of a real session on this machine with seven
  subagents (`39fb2482-…/subagents/`): the meta file holds `agentType` ("Plan"), `description`
  ("Plan terminal Claude implementation"), `toolUseId` (the parent's `Agent` call),
  `requestShape` ("background") and `finished`. Every line of a subagent transcript has
  `"isSidechain": true` and its `agentId`, which is why the session view drops them.
- **How the parent links to them.** The parent's `Agent` tool call has the id the meta file
  names in `toolUseId`, and its answer says "Async agent launched successfully … agentId: …".
  When the subagent stops, the parent transcript gets a `queue-operation` line holding a
  `<task-notification>` with its status.
- **Background commands.** A `Bash` call with `run_in_background` is answered with "Command
  running in background with ID: <id>. Output is being written to: <path>".

**In the crate:** `tasks::subagents_of(transcript)` lists a session's subagents with their meta;
`Conversation::agent_calls()` gives each turn's `Agent` call ids to join them;
`Follower::open_subagent` follows a subagent's transcript keeping its sidechain turns;
`tasks::background_in(result)` reads a background command and its output file from a tool
answer.

**Plan (T13):** a strip above the box lists the session's subagents and background commands,
running first, each with its description and state. Clicking one opens its conversation (a
subagent) or a live tail of its output file (a command) in the same view, with a breadcrumb back
to the session; an `Agent` row inside a turn opens the same thing.

### (c) The status line: usage and context

**What his setup is today.** Both profiles' `settings.json` set `statusLine` to a command that
runs Orca's hook `~/.orca/agent-hooks/claude-statusline.cmd`. That hook only acts inside an Orca
pane (it needs `ORCA_PANE_KEY` and related variables), saves the JSON it receives and forwards
it to Orca when it contains `rate_limits`; it prints nothing for Claude Code to show. So the
usage and context he sees come from that JSON, not from a script Hangar could run by itself.

**The data Claude Code gives a status line.** On every update it runs the command with a JSON
on stdin that includes `session_id`, `transcript_path`, `model`, `cost.total_cost_usd`,
`context_window.context_window_size`, `context_window.used_percentage`,
`context_window.current_usage`, `rate_limits.five_hour.used_percentage` and
`rate_limits.seven_day.used_percentage`.
[code.claude.com/docs/en/statusline](https://code.claude.com/docs/en/statusline)

**Two ways for Hangar to show it:**

1. **From the transcript, with no setup.** Every assistant line carries `message.usage`
   (`input_tokens`, `cache_creation_input_tokens`, `cache_read_input_tokens`, `output_tokens`)
   and `message.model`. The context in use is the sum of the three input counts of the last
   assistant line; the window size comes from the model. This gives context, not rate limits.
2. **The same JSON Claude Code gives its status line, for rate limits and cost.** Hangar
   cannot ask Claude Code for it; it has to be handed it. A small Hangar status line command,
   set in the profile's `statusLine`, writes the JSON to `<state dir>/statusline/<session id>.json`
   and then runs the previous command with the same stdin, so Orca keeps receiving it. Hangar
   reads that file beside the transcript.

**Plan (T13):** (1) first, in the crate, as a `Usage` read from the last assistant line; (2)
after the user agrees to the `settings.json` change in both profiles, since it edits his Claude
Code setup.

### (d) A media panel: every image, document and path shared

**Data.**

- Images pasted into a message or returned by a tool (screenshots) are `image` content blocks
  with base64 data. The model records each one as `Image { line, media_type, encoded_len }`
  without copying the bytes; the client reads that line again to decode it when shown.
- Files named in a message: paths ending in an image suffix are already resolved against the
  worktree (`View::pictures`); documents and other paths come from `md::path_in`, which already
  decides which code spans name a file.
- Screenshot groups: images in one turn, or in turns a minute apart, form one group, the way
  the gallery shows them today.

**Plan (T14):** a side panel per conversation listing images, groups, documents and paths,
newest first, each jumping to its turn. In the iced client, images use iced's own `image`
widget (iced feature `image`, which decodes with the `image` crate and needs no system library
on Windows or Linux). Video is the costly part:

- `iced_video_player` plays through GStreamer. On Linux that is a package install. On Windows
  it needs the GStreamer runtime installed and the gstreamer-rs build setup, which its own
  README calls hard on Windows.
  [iced_video_player](https://github.com/jazzfool/iced_video_player)
- The cheaper first step is opening a video in the system player and showing a poster frame,
  extracted once with `ffmpeg` when it is installed. Embedded playback waits until videos are
  common enough in his sessions to justify GStreamer on Windows.

### (e) Watching the browser Claude drives, live, inside Hangar

**Feasible for Chromium.** The Playwright MCP server can attach to an existing browser instead
of launching its own: `--cdp-endpoint http://localhost:9222` (or `PLAYWRIGHT_MCP_CDP_ENDPOINT`).
[playwright.dev/mcp/configuration/options](https://playwright.dev/mcp/configuration/options).
Chrome accepts several DevTools connections at once, so Hangar can attach to the same browser
and call `Page.startScreencast`, which sends each repainted frame as a JPEG
(`Page.screencastFrame`, acknowledged with `Page.screencastFrameAck`).
[Chrome DevTools Protocol, Page domain](https://chromedevtools.github.io/devtools-protocol/tot/Page/#method-startScreencast)

**Plan (T15):**

1. Hangar launches one Chromium per session with `--remote-debugging-port=<free port>` and a
   profile folder in the state dir, and starts that session's Claude Code with the Playwright
   MCP pointed at it through the session's MCP config, so his global setup does not change.
2. A "Navegador" tab in the conversation connects to the same port, lists the pages and shows
   the active one with `Page.startScreencast` at the panel's size. Read-only first; clicks and
   keys can be sent back later with `Input.dispatchMouseEvent` and `Input.dispatchKeyEvent`.
3. Switching chats switches the tab to that session's browser; coming back resumes its stream.
   A browser's WebSocket URL changes on every launch
   ([playwright-mcp#1319](https://github.com/microsoft/playwright-mcp/issues/1319)), which is why
   Hangar owns the launch and the port.

The client needs a WebSocket client for this (`tungstenite` is the usual crate) and a JPEG
decode per frame (the `image` crate, already pulled in by iced's `image` feature).

**Built (T15), differently on one point:** Hangar does not launch a browser per session. It
watches the browser the session's own Playwright MCP server launched, which the daemon finds
in the session's process tree, and every session Hangar starts gets a `PLAYWRIGHT_MCP_CONFIG`
that makes that browser open a DevTools port. The view is a mode of the session's pane rather
than a chat tab, so it works from the terminal too. See [browser-view.md](browser-view.md).

## Chat mode formatted like T3 Code (S22)

The user wants to read his sessions in chat mode instead of the terminal, and today small things
stop him. The clearest one: when a background task finishes, Claude Code's harness (the program
around the model, which runs tools and feeds results back) writes a message into the
conversation under his role, and hangar-next shows it as if he had typed it:

```text
vos  14:05
<task-notification> <task-id>b7x2k</task-id> <tool-use-id>toolu_01…</tool-use-id>
<output-file>C:\Users\…\tasks\b7x2k.output</output-file> <status>completed</status>
<summary>Background command "cargo test" completed (exit code 0)</summary>
</task-notification>
```

He also cannot select text, wants edits and files previewed inline, wants to fold parts away to
gain room, open files and links in Hangar's editor, see more context when hovering a path or a
function, and stop seeing finished tasks in the background strip. He likes that the bottom
section (the box, the footer and the strip) is always visible; that stays. The reference is
[T3 Code](https://github.com/pingdotgg/t3code), an open source chat UI for coding agents.

In this section a **harness message** is any line Claude Code writes into the transcript that
neither the user nor the model wrote: notifications, reminders, command echoes, hook output.

### What each client draws today

- **The parser decides who spoke.** `crates/hangar-chat/src/model.rs` (`entry_of`, line 435)
  turns every `user` line into a turn by the user unless its text starts with one of five
  `MACHINE_MARKERS` (line 30): the compaction summary, `<command-name>`,
  `<local-command-stdout>`, `<system-reminder>` and the old `Caveat:` line. Those are dropped;
  everything else is "his". `hangar_core::chat::is_machine_prompt` (`chat.rs:281`) holds the
  same list for the phone, and the parity tests keep the two equal. This is why the
  notification above renders raw: `<task-notification>` is not in the list.
- **hangar-next** (`crates/hangar-next/src/app/chat.rs`) draws each turn with `turn_view`
  (line 1258): a head with "vos" or "el agente", the time and "Copiar", the markdown through
  `blocks_view` and iced's `rich_text`, then the steps, pictures and attachment chips. Runs of
  tool-only turns fold into one row (`tools_view`, line 1349). `rich_text` cannot be selected,
  so "Copiar" (the whole message) is the only way to copy. The strip "En segundo plano"
  (`strip_view`, line 1765) lists every subagent and background command of the loaded turns,
  finished ones included (`○`, `■ … · terminó`).
- **Running or finished is guessed.** `chat/worker.rs:228` calls a background command running
  when its output file changed in the last 15 seconds (`RUNNING_WITHIN`), so a quiet build
  looks finished and nothing is ever removed. Subagents use their meta file's `finished`.
- **The GTK window** (`src/chatview.rs`) reads through the same `hangar-chat` model since T16,
  so it shows the same raw notifications. Its labels are selectable (`marked`, line 981), one
  label at a time; its steps open in a `gtk::Expander` built on first open (line 836).

### What a transcript holds besides what people said

Counted over the 25 most recent transcripts in `~/.claude/projects` on 2026-11-28 (shapes and
tag names only were read). "Today" is what hangar-next shows.

| Kind | How it is written | Lines | Today |
| ---- | ----------------- | ----- | ----- |
| Task notification | `user` line, text `<task-notification>` with `task-id`, `tool-use-id`, `output-file`, `status` (completed, failed, stopped, killed), `summary`, sometimes `note`, `result`, `usage`, `event`; newer lines add `origin.kind: "task-notification"` | 271 | Raw XML as "vos" |
| His messages | `user` line, plain text, `origin.kind: "human"` on newer lines | 271 | A turn by "vos" |
| System reminder | `<system-reminder>`, almost always `isMeta: true` | 28 | Dropped |
| Slash command | `<command-message>` then `<command-name>` and `<command-args>` | 14 | Dropped when `<command-name>` comes first, raw when `<command-message>` does (8) |
| Command caveat | `<local-command-caveat>`, `isMeta: true` | 7 | Dropped |
| Local command output | `<local-command-stdout>` (`/cost`, `/model`) | 6 | Dropped |
| Shell mode (`!` in the box) | `<bash-input>`, then `<bash-stdout>` and `<bash-stderr>` | 10 | Raw XML as "vos" |
| Interrupted turn | text block `[Request interrupted by user]` | 6 | A message by "vos" |
| Compaction | summary `This session is being continued…` with `isCompactSummary`; a `system` line `compact_boundary` with `preTokens`, `postTokens`, `trigger` | 6 + 9 | Summary dropped, boundary skipped |
| Images | `image` blocks plus the text `[Image #4]` | 3 | Pictures inline; the `[Image #4]` text stays |
| Tool results | `user` line of `tool_result` blocks plus `toolUseResult`: `structuredPatch` and `originalFile` for Edit and Write, `file` (`filePath`, `content`, `startLine`, `numLines`) for Read, `stdout`, `stderr`, `backgroundTaskId` for Bash, `agentId`, `outputFile` for Agent | 4,140 | Answer filed on its call, clipped to 1,200 characters; `toolUseResult` ignored |
| Subagent result | the `Agent` call's answer "Async agent launched…", later a task notification with `result` and `usage` | 73 | Answer in the tool row; the notification raw |
| Hook output | `attachment` lines `hook_success`, `hook_additional_context`, `hook_system_message`; `system` line `stop_hook_summary` | 12,000+ | Skipped |
| Turn bookkeeping | `system` lines `turn_duration` (`durationMs`), `away_summary`, `local_command`; attachments `queued_command`, `task_status`, `edited_text_file` | about 780 | Skipped |

Lines marked `isMeta` and every line whose `type` is not `user` or `assistant` are already
skipped before parsing (`is_bookkeeping`, `model.rs:375`), which is what keeps following cheap.

### What T3 Code does

Read from `main` of `pingdotgg/t3code` on 2026-11-28, mostly
`apps/web/src/components/chat/`. Strings are quoted as T3 Code ships them, in English.

- **Tool runs are one row.** A run of calls closes into a row such as "Ran 3 commands",
  "Read 2 files" or "Changed 4 files", naming at most the two main kinds of action
  (`summarizeToolGroup`, `packages/client-runtime/src/work-log/presentation.ts`), with an icon
  per kind (read, edit, command, search, subagent, thinking), the time and a chevron. Open, the
  entries are one 24-pixel line each, "src/a.ts +3 more" for edits, and a body opens on its own
  (`TimelineWorkGroupRows.tsx`, `TimelineWorkEntryRow.tsx`). Command output opens in a box that
  follows its end and says "No output." or "Earlier output not shown" (`CommandOutputPanel.tsx`).
- **A failed call** keeps its row and gets a tinted icon and a trailing ✗; a running one
  shimmers, and the live row says "Thinking" or "Working for 12s".
- **Edits** show their paths in the row; the diff lives in a side panel (`DiffPanel.tsx`) scoped
  to "Changes", "Uncommitted", "Latest turn" or one tool call ("Open diff"), stacked or split,
  each file loaded when it comes within 600 pixels of the screen. There is no diff inside the
  timeline.
- **Notifications and system rows.** A notification is a work-log row with an icon by source
  (subagent, command, background task, system). A system event is a centred pill between two
  hairlines (`TimelineSystemDivider.tsx`); compaction reads "Context compacted 120k → 40k
  tokens".
- **Background work is a banner above the composer**, "Running · <label>", with the elapsed
  time, "Details" (a dialog listing each task with its live output) and "Stop"
  (`ThreadActivityBanners.tsx`, `BackgroundWorkDetails.tsx`). When a task finishes the banner
  goes away and its result lands in the timeline as a notification row; no toast.
- **Thinking** is one line, "Thinking" while live with up to four lines of the current thought,
  "Thought" once done, opening into the full trace.
- **Folding.** A long message folds only when it is at least twice the folded height (22rem
  against an 11rem clip, `useTallEnoughToFold.ts`), so opening it always shows at least double;
  "Show full message" and "Show less". Tool groups start closed. Find opens folded content on a
  match.
- **Selection and copy.** Message text is selectable (it is a web page); row headers are not.
  Selecting text in an answer shows a toolbar with "Cite", which quotes it into the composer
  (`AssistantSelectionToolbar.tsx`). Rows covered by a selection are kept mounted so the
  virtual list does not drop them. "Copy message" per message; "Copy code", "Wrap lines" and
  "Run in terminal" per code block.
- **File links** are chips with a file icon and the path as tooltip (`MarkdownFileLink.tsx`).
  A plain click opens the app's own file preview at the line (`path:line:col` is split by
  `splitFilePathPosition`); Ctrl or Cmd click opens the external editor. The context menu has
  "Open in <editor>", reveal in the file manager, "Copy relative path" and "Copy full path".
- **Find and minimap.** "Find in thread" with "n/m" matches; a minimap rail with one mark per
  user message, a hover card with his text and the final answer, shown from two turns on.
- **Performance.** A virtualized list (`LegendList`) that keeps the end in view within 40
  pixels, "Load earlier turns" at the top, and timers updated without re-rendering rows; the
  README treats a dropped frame as a bug.
- **Composer.** Always outside the scrolling list, so it never scrolls away. Messages sent
  while the agent works are queued and can be edited; a "Stash" keeps prompts for later.

What we take: the one-row tool runs with action kinds, the dividers, background work above the
box that disappears when done, folding only what at least doubles, plain click for the app's
own viewer and Ctrl+click for the external editor, and selection that survives scrolling.
Where we go further because he asked: diffs and file previews inside the conversation, and
hover popovers, which T3 Code does not have.

### The design, item by item

Each item says the problem, the change, its priority (**must** before he switches, **should**,
**later**), the files, and an acceptance test. Tests in hangar-next use iced's headless
simulator `iced_test` the way `crates/hangar-next/src/app/ui_tests.rs` already does. UI strings
are Spanish, like the rest of the client.

#### 1. Harness messages as compact rows (must, both clients)

**Problem.** The notification above takes five lines under "vos", and in the transcripts
counted there are as many notifications (271) as messages he typed (271).

**Change.** `hangar-chat` classifies, the clients draw. A new module
`crates/hangar-chat/src/harness.rs` reads a `user` line's text (and `origin.kind` when present)
into one of:

| Kind | Row |
| ---- | --- |
| `TaskNotification { task_id, tool_use_id, output_file, status, summary, result }` | `✓ cargo test terminó · 14:05 ▸`; `✗` and the danger colour for failed or killed; opening it shows `result` as markdown, the `usage` numbers, and two buttons, "Abrir la salida" (the output file in the editor) and "Ir a la llamada" (scrolls to the turn whose call has `tool_use_id`) |
| `SlashCommand { name, args }` | His turn, drawn as a chip `/loop 5m /foo`, since he did type it |
| `Shell { input, stdout, stderr }` | His turn `! cargo test` with the output folded under it, monospace |
| `CommandOutput(text)` | Folded row "Salida de /cost" under the command |
| `Interrupted` | A thin divider "Interrumpiste al agente" |
| `Compaction { before, after }` | A divider "Conversación compactada · 314k → 31k tokens", the summary folded inside |
| `Other(tag)` | Any other text that is one `<tag>…</tag>` and not `origin.kind: "human"`: a folded row "Mensaje del sistema · tag", so a new tag never shows raw again |

`Entry` gains `kind: Kind` (`Said` or `Harness(Harness)`); `Turn` stays as it is, so the
parity tests compare the `Said` entries only and the phone keeps working. The compaction
divider needs the `compact_boundary` line, which `is_bookkeeping` skips: it is let through by
its `"subtype":"compact_boundary"` prefix check, still without a full parse of other lines. A
notification also updates the task it names (item 7). The `[Image #4]` text next to a picture is
dropped from the rendered text.

**Files.** `crates/hangar-chat/src/{harness.rs,model.rs,window.rs}`,
`crates/hangar-next/src/app/chat.rs` (a `harness_view` beside `turn_view`), `src/chatview.rs`
(the same rows as GTK labels and expanders).

**Test.** In `hangar-chat`, one fixture line per kind above (made-up ids, real shapes) gives the
expected `Kind`; a line with an unknown tag gives `Other`. In `iced_test`, a conversation holding
one notification shows "terminó" and no text containing `<task-notification>`, and a click on
the row shows "Abrir la salida".

#### 2. Text that can be selected (must)

**Problem.** In hangar-next nothing in a turn can be selected; he copies a whole message or
nothing. In GTK each label selects alone, so a selection cannot cross two paragraphs.

**Change.** A widget `crates/hangar-next/src/chat/select.rs` draws a block's spans with iced's
`Paragraph` and implements selection itself: iced 0.14's `Paragraph` gives `hit_test`,
`span_bounds` and `grapheme_position` (in `iced_core::text::paragraph`), which is what drawing
a selection needs. The selection lives in `ChatSession`, from `(turn, block, offset)` to
`(turn, block, offset)`, so a drag crosses blocks and turns. Drag selects, double click a word,
triple click a paragraph, Shift+click extends, dragging past the edge scrolls (the terminal has
the same bug, number 7 in `docs/client-bugs.md`), Ctrl+C copies plain text with code blocks as
written. A click that does not move still opens a link; a drag that starts on a link selects.
Tool rows, notification rows and previews use the same widget. The GTK window keeps its
per-label selection.

**Files.** `crates/hangar-next/src/chat/select.rs` (new), `app/chat.rs` (`rich` and
`blocks_view` move to it).

**Test.** `iced_test`: drag from the first word of one turn to the middle of the next, press
Ctrl+C, and the clipboard test hook holds both pieces of text in order; a click on a link with
no drag still sends `ChatMsg::Link`.

#### 3. Inline previews of edits and files read (must for edits, should for reads)

**Problem.** An `Edit` shows as `Edit(src/app.rs)` and its answer "The file … has been
updated", clipped. To see what changed he opens the diff view or the terminal.

**Change.** The model records, per tool call, where its `toolUseResult` is, the way images are
recorded (`Image { line, … }`): `Preview::Diff { line, path, added, removed }` for Edit, Write
and MultiEdit (counted from `structuredPatch` while parsing), `Preview::File { line, path,
start, lines }` for Read. The text stays in the file and is read again when the row is drawn,
because `originalFile` holds the whole file. The row shows `src/app.rs +12 −3`; open, it shows
the hunks with `crates/hangar-editor`'s inline diff view (`diff_view.rs`), read-only, colours
and both line numbers included. A Read opens as the first 12 lines with line numbers and
"Abrir en el editor" at `start`. Each agent turn that edited files ends with one line
`3 archivos · +40 −8` that opens the Revisión view (`docs/files-experience.md`, item 1) on
those files.

**Files.** `crates/hangar-chat/src/{model.rs,window.rs}`, new
`crates/hangar-next/src/chat/preview.rs`, `app/chat.rs`; `hangar-editor` used, not changed.

**Test.** In `hangar-chat`, an Edit line with a two-hunk `structuredPatch` gives `Preview::Diff`
with the right counts and no copied text. In `iced_test`, the row shows "+12 −3", and opening it
shows a removed line's text.

#### 4. Folding and density (must for folding, should for density)

**Problem.** A long answer, a 200-line code block or a run of 30 tools pushes the rest off
screen, and only tool runs fold today.

**Change.** Every turn head gets a fold arrow. A message folds to 12 lines only when it has at
least 24, T3 Code's rule that opening a fold must at least double what shows, with "Mostrar todo
(84 líneas)" and "Mostrar menos"; a code block folds the same way past 20 lines; thinking is one
line "pensó · 12 s" until opened. The tool-run row names actions the way T3 Code does,
"Ejecutó 6 comandos · Leyó 2 archivos", the two main kinds only, before the last call's line.
Search (Ctrl+F) opens the folds that hold a match. The header gets "Plegar todo" and "Desplegar todo", and
Ctrl+E folds the turn under the pointer. Folds are kept per `TurnId` in `ChatSession`, so a
poll never reopens what he closed. A setting `chat.density` in `config.json`, `"cómoda"` or
`"compacta"`, changes padding, puts tool rows and notifications on one line each and keeps
previews closed. The bottom section (box, footer, strip) stays pinned in both densities; in
compact density the strip and the footer share one line.

The strip is one thin row however many tasks run: two or more running fold into one chip,
at most two other tasks get a chip of their own (names cut at 28 characters) and the rest wait
behind "+N", the strip stops at 340 px, and beside it the footer stays on one line. A click on a
folded chip opens their list over the bottom of the messages, at most 280 px tall before it
scrolls, so the list never moves up (`ui_tests_strip`, with 1, 3 and 12 running).

**Files.** `app/chat.rs`, `crates/hangar-core/src/config.rs` (the setting),
`docs/client-parity.md` (new items).

**Test.** `iced_test`: a 100-line message shows "Mostrar todo (100 líneas)"; clicking it
shows the last line; a new poll keeps it open; with `compacta` the strip and footer are one row.

#### 5. Paths and links open in Hangar's editor (must)

**Problem.** A path such as `src/app.rs:42` opens VS Code (`attach::open_at`,
`chat/attach.rs:195`); paths inside tool rows and notifications are not links at all.

**Change.** One link model for chat and terminal: the parser of
`docs/terminal-experience.md`, item 2 (`attach::split_line` plus the `(line,col)`, range,
Git Bash and `file:///` forms), with existence checked off the UI thread. A path opens an editor
tab at the line through `hangar_proto::code::Place` once T29 adds the editor tab, VS Code until
then. Tool rows link their `file_path`, notification rows their output file. A claude.ai
artifact link opens D3's artifacts viewer (`docs/context-ui.md`, N16), other URLs the browser.
Right-click on any link: "Abrir en el editor", "Abrir en VS Code", "Copiar ruta", "Copiar
ruta completa", "Mostrar en el explorador". As in T3 Code, a plain click opens Hangar's own
editor and Ctrl+click the external one (VS Code); in chat links are drawn as links and a drag
selects (item 2), so a plain click is safe here, while the terminal keeps Ctrl+click (L53).
Paths render as chips with a file icon, the full path in the tooltip.

**Files.** `chat/attach.rs` (shared parser), `chat/markup.rs`, `app/chat.rs`, and the editor
tab of T29.

**Test.** A table test over every path form; `iced_test`: a click on `src/a.rs:12` in a turn
sends the open message with line 12, and a path that does not exist is plain text.

#### 6. Hover popovers on paths, code and symbols (must for paths, should for symbols)

**Problem.** To know what `follow_poll` or `src/app.rs:1958` is, he has to open it.

**Change.** Resting the pointer 500 ms on a link or a code span (the delay of `hover_tip`, with
bug 9 of `docs/client-bugs.md` fixed) opens a popover placed from the span's bounds (item 2's
widget knows them). It stays while the pointer is inside, Esc closes it, and moving away cancels
its request.

- **A path**: the lines around the target, read with `CodeRequest::Read`, coloured by
  `hangar-editor`, plus the file's git mark; buttons "Abrir" and "Ir a la definición" when the
  line has a name.
- **A path with a position** (`src/app.rs:42:7`): `CodeRequest::Hover` at that point, the type
  and documentation the language server gives (what `hangar def` uses).
- **A bare symbol** in a code span: today's protocol needs a file and position, so the client
  looks for the name in the files this turn's tool calls touched (`CodeRequest::Symbols` on each)
  and asks `Hover` and `Definition` there. A later `CodeRequest::WorkspaceSymbol { worktree,
  query }` (the language server's `workspace/symbol`) finds names in files the turn did not
  touch; adding a request is not a breaking change.

Answers are cached per worktree and text for the session; when no server is installed the
popover shows the lines only, never an error.

**Files.** new `crates/hangar-next/src/chat/hover.rs`, `app/chat.rs`; later
`crates/hangar-proto/src/code.rs`, `crates/hangard` and `crates/hangar-lsp` for
`WorkspaceSymbol`.

**Test.** `iced_test` with a fake daemon that answers `Read` and `Hover`: move to a path span,
advance 500 ms, the popover shows the line's text; move away before 500 ms and no request is
sent.

#### 7. The background strip shows only what is running (must)

**Problem.** Every subagent and command of the loaded turns stays in "En segundo plano",
finished ones marked `○` or `terminó`, and the 15-second guess marks a quiet build finished.

**Change.** A task's state comes from what Claude Code says: its task notification (`status`,
joined by `task-id` to the command's `backgroundTaskId` or the subagent's `agentId`, and by
`tool-use-id` to the call) and the subagent's meta `finished`. The output file's age is used
only when neither exists. Finished tasks leave the strip at once; the strip ends with
"3 terminadas · 1 falló", which opens a popover with each finished task, its status, summary,
duration and "Abrir la salida". With nothing running the strip collapses to that chip beside
the footer. The notification row in the conversation (item 1) remains the record, which is
what T3 Code does: its banner goes away and the result lands in the timeline. Each running chip
shows its elapsed time ("cargo test · 2 min"), drawn without rebuilding the turns.

**Files.** `crates/hangar-chat/src/tasks.rs` (`Conversation::task_states`), `chat/worker.rs`
(`commands`, `RUNNING_WITHIN`), `app/chat.rs` (`strip_view`).

**Test.** Worker test: a command followed by a `completed` notification for its id is not
running, even with a fresh output file. `iced_test`: the strip no longer shows the command and
shows "1 terminada"; clicking it lists the command.

#### 8. Long conversations stay fast (must, a constraint on every item above)

- Classification is a prefix check on text already parsed; no item adds a full parse of the
  lines `is_bookkeeping` skips.
- Previews and harness bodies are read when drawn, not when followed, and only for rows inside
  the drawn window (`OVERDRAW`, `app/chat.rs:31`); their heights are measured with the same
  `sensor` as turns, so the scroll anchor holds when a preview opens.
- The selection widget caches each block's `Paragraph` per width; a poll that changes one turn
  relays out that turn only. Turns covered by a selection stay drawn when scrolled out of the
  window, as T3 Code pins them, so a long selection is not lost.
- Hover requests are debounced and cancelled; at most one is in flight per conversation.
- Budget, checked with the existing bench plus an `iced_test` scroll over 400 loaded turns: a
  poll under 1 ms, a frame under 8 ms, opening a 300-line diff preview under 16 ms.

#### Later

All four were built on 2026-11-28 (see "The later list, built" at the end).

- [x] A selection toolbar, "Citar en la respuesta", that pastes the selected text into the box
  as a quote.
- [x] The `turn_duration` line as "trabajó 4 min" at the end of each agent turn.
- [x] Queued messages as chips above the box, "En cola", until Claude Code takes them. The
  transcript records them as `queue-operation` lines (`enqueue` with the text, then `dequeue`,
  `remove` or `popAll`), not as `queued_command`.
- [x] A minimap of the conversation beside the scrollbar, his messages and failures marked.

### Must-have list for the switch

1. Harness messages as compact rows, in both clients (item 1).
2. Selectable text across blocks and turns, Ctrl+C (item 2).
3. Inline diff previews of edits, and the per-turn changes line (item 3).
4. Folding of turns, long messages, code and thinking; the bottom section pinned (item 4).
5. Paths and links open in Hangar's editor at the line, from turns, tool rows and notifications
   (item 5).
6. Hover popover on paths (item 6).
7. The strip shows only running tasks, finished ones behind a counter (item 7).
8. The performance budget of item 8.

### Tasks for T35

T35 starts after T5c-1, which edits `app/chat.rs` now. Each line is one unit with its tests and
docs, in order; the `hangar-chat` units come first because both clients read them.

| Task | What | Files | Needs |
| ---- | ---- | ----- | ----- |
| T35a | Harness kinds and classifier, `Entry.kind`, compaction boundary, `[Image #N]` dropped, parity tests on `Said` | `crates/hangar-chat/src/{harness,model,window}.rs` | none |
| T35b | Task states from notifications and meta; strip with running tasks only and the "terminadas" chip | `hangar-chat/src/tasks.rs`, `hangar-next/src/chat/worker.rs`, `app/chat.rs` | T35a |
| T35c | Harness rows in hangar-next and in the GTK view | `app/chat.rs`, `src/chatview.rs` | T35a |
| T35d | Selectable text widget; turns, rows and previews moved onto it | `chat/select.rs`, `app/chat.rs` | none |
| T35e | Preview locators in the model; diff and file previews; per-turn changes line | `hangar-chat/src/model.rs`, `chat/preview.rs`, `app/chat.rs` | T35a |
| T35f | Folding, "Mostrar todo", Ctrl+E, `chat.density` | `app/chat.rs`, `hangar-core/src/config.rs` | T35d |
| T35g | One link parser for chat and terminal; links in tool and notification rows; context menu; editor tab when T29 lands | `chat/attach.rs`, `chat/markup.rs`, `app/chat.rs` | T35d; T33 shares the parser |
| T35h | Hover popovers on paths and positions; symbol lookup through the turn's files | `chat/hover.rs`, `app/chat.rs` | T35d, T35g |
| T35i | `CodeRequest::WorkspaceSymbol` in the protocol, daemon and language servers | `hangar-proto/src/code.rs`, `hangard`, `hangar-lsp` | should-have, after T35h |
| T35j | The performance budget measured and recorded here; parity items added to `docs/client-parity.md` | bench, `ui_tests.rs`, docs | all above |

### What T35 built

Built on 2026-11-28. The simulator tests are in `crates/hangar-next/src/app/ui_tests_chat.rs`.

- **Harness rows (item 1).** `crates/hangar-chat/src/harness.rs` reads every kind in the
  table; which texts are harness is `hangar_core::chat::is_harness_text`, shared with the
  phone, so the phone drops them too. A line written with `origin.kind: "human"` stays his.
  Shell mode differs from the design: `<bash-input>` and its output are two rows, the output
  folded, because they are two transcript lines and joining them across a page boundary is
  not worth the bookkeeping. Both clients draw the rows; the GTK window uses its own labels and
  expanders.
- **The strip (item 7).** A task ends when its notification says so (`hangar_chat::ending`,
  joined by task id or by the call); the output file's age is used only when there is none.
  Running tasks show with their elapsed time, a failed one stays as a red chip until he opens
  it, and the rest wait behind "N terminadas · M falló", which opens a list with "Abrir la
  salida".
- **Edit previews (item 3).** `crates/hangar-chat/src/preview.rs` counts `+N −M` from
  `structuredPatch` while following and reads the hunks back from that one line when the row
  opens. Edits show folded under their turn, or under a closed run of tool turns, with a total
  when there are two or more. A read shows its first 12 lines inside the opened step. The
  "Revisión" view the total line was to open does not exist in hangar-next yet; the line is
  text.
- **Folding (item 4).** Messages of 24 lines or more show their first 12 and "Mostrar todo
  (N líneas)"; every turn head has a fold arrow; the header has "Plegar todo" and "Desplegar
  todo"; a search hit opens the folds that hold it. Folds live in the thread by turn id, so a
  poll keeps them. Since then: a code block of more than 20 lines shows its first 12 and
  "Mostrar todo el código (N líneas)"; Ctrl+E folds the turn under the pointer;
  `"chat": {"density": "compacta"}` in `config.json` (`ChatRecord` in
  `crates/hangar-core/src/config.rs`) takes padding off. Compact density does not yet put tool
  rows and notifications on one line each.
- **Selection (item 2).** `crates/hangar-next/src/chat/select.rs` draws each line of a message
  and reports presses, drags and releases by `(turn, line, byte)`; the selection crosses lines
  and turns, double click takes a word, triple click a line, Shift+click extends, Ctrl+C
  copies with code lines as written, Esc clears it. It is a custom widget, so hangar-next
  turns on iced's `advanced` feature. Tool rows, notification rows and previews
  are not on it yet.
- **Links (item 5).** A plain click on a path in a message opens it at its line, through
  `attach::open_at` until T29's editor tab exists; a tool row that names a file has a "↗"
  that opens it; notification rows open their output file. The parser is now one, shared with
  the terminal: `hangar_core::links` (`find`, `location`, `resolve`, `osc8`), so a chat path
  reads `path:12:3`, `path(12,3)`, a range `path:10-20` and Git Bash's `/c/...` the way the
  terminal does; `crates/hangar-next/src/terminal/links.rs` keeps only the tooltip's words.
  Not built: chips for paths and the right-click menu.
- **Hover (item 6).** Resting 500 ms on a path in a message opens a popover under its line with
  the lines around its target, the target lit; a web address shows itself; moving away or Esc
  closes it, and a delay that ends after he left opens nothing. Since then, a name in code
  (`follow_poll`, `Thread::apply`, `now_ms()`, `ChatSession`; a plain lowercase word is left
  alone) is found in the files the turn and the ten turns before it touched or named: each
  file's outline through `CodeRequest::Symbols`, then `CodeRequest::Hover` on the name. The
  popover shows the signature, the file and line, and the lines around it; a click on the
  name opens the definition. Answers are kept per session (`crates/hangar-next/src/chat/hover.rs`).
  A path with a position still shows its lines, not the server's hover.
- **T35i.** `CodeRequest::WorkspaceSymbols` (names anywhere in the worktree, with Hangar's own
  name index when no server answers) is built by the editor unit on its own branch; chat's
  symbol lookup can ask it for names the turn's files do not hold once both are merged. This
  unit did not add a second request for the same thing.
- **Speed (item 8).** Harness kinds come from a prefix check on text already parsed; previews
  are read only when opened; the compaction line is the one system line let through, by a
  substring check. The budget, measured on 2026-11-28 by `chat_speed_over_a_long_conversation`
  (`cargo test -p hangar-next chat_speed -- --ignored --nocapture`) over 400 loaded turns, in a
  debug build on the Windows laptop, since a release build of the tests did not fit the
  machine's shared load that day:

  | What | Budget | Measured (debug) |
  | ---- | ------ | ---------------- |
  | A poll: one line read, parsed and applied | 1 ms | 0.32 ms |
  | The view built for a frame | 8 ms (with drawing) | 1.75 ms |
  | The view drawn by iced's software renderer | | 19 ms |
  | A scroll (the rows for a new offset) | | 0.002 ms |
  | A 300-line diff preview built and drawn | 16 ms | 0.68 ms + 11.8 ms |

  The drawing figures come from the simulator's CPU renderer in a debug build, which is far
  slower than the window's GPU renderer in release; the poll and the view build already meet
  the budget in debug. While measuring it, the minimap crashed the client on a long
  conversation (iced adds `FillPortion`s in a `u16`); its portions are now scaled to
  thousandths, with a test of 120 tall turns.

### Room for the messages

He said the chat felt cramped: "optimicemos mas el espacio por ejemplo cuando estamos en modo
chat se siente bien pequeno el espacio porque hay muchas cosas arribas etc". Measured with
iced's simulator in a 1280x800 window, a conversation of 32 turns, his footer and one running
command (`at_1280_by_800_the_messages_take_most_of_the_chat_area` in `ui_tests_chat.rs`). The
chat area is the pane from the top of the chat header to the window's bottom edge, 696 px.

| What | Before | After |
| ---- | ------ | ----- |
| Messages viewport | 423 px (61%) | 551 px (79%) |
| Everything else (chat header, footer, strip, composer) | 273 px | 145 px |

What changed:

- The footer (📍 and ⏭️) and the background chips are one row, its two lines side by side and
  wrapping only when they do not fit; the row is gone when both are empty.
- Two or more running tasks fold into one chip, "▶ 2 en segundo plano", which lists them.
- The composer is one row: "/", "Adjuntar" and the microphone on the box's left, "⌨" and
  "Enviar" on its right. The row of keys for the agent (Esc, Enter solo, ⇧Tab, arrows,
  Ctrl+C) waits behind "⌨".
- The message column grew to 900 px (it was 820) with 12 px side padding (it was 24). The
  next section narrows it again, on purpose, and gives the width beside it to the rails.

The session header above the chat belongs to the window and is not counted here. Since the
chat header joined it, the area is measured from that shared row.

Later he still felt the rows under the messages took his reading room. Measured at 1440x1000
from where the messages end to the window's status bar, with his footer asking for him and 13
finished tasks (`ui_tests_composer.rs`), they went from 149 px to 68 px: the box became one
line with its buttons inside it, and the footer's two lines show only while the answer that
says them is scrolled out of view. `docs/decisions.md` has why.

### The reading column and the rails

He then said the problem was the height, not the width: "el chat horizontalmente deberia estar
con un tamano maximo como en t3 code y centrado pero con espacio para las cosas latareales".
T3 Code keeps its timeline and composer in one `max-w-3xl` column (768 px), centred.

- **One column for everything.** The list, the footer row, the list of finished tasks and the
  box sit in one column, at most 768 px of text plus 16 px on each side (`chat::side::COLUMN`,
  800 px). On a narrower pane the column fills it, keeping the 16 px. The column is laid out
  from the pane's own width (iced's `responsive`), so split panes centre correctly, and the
  minimap and the media panel are left out of the centring so the list and the box line up
  (`the_list_and_the_box_share_one_centred_column_at_1280_and_1920`).
- **Rails in the room beside it.** When each side has room for a 240 px rail, plus 16 px to the
  column and 16 px to the scrollbar, the rails are laid over the list's empty sides, at most
  300 px each; the list stays underneath, so the wheel between them still scrolls it.
  - **Left, "Tus mensajes":** the first line of each of his messages (60 characters), a click
    scrolls to that turn through the minimap's jump, and the one at the top of the view is
    marked with the accent bar. The minimap stays as the thin strip at the list's right edge:
    it marks every turn and failures, the outline only his messages, so they answer different
    questions.
  - **Right, "En esta conversación":** "Archivos cambiados", every file the loaded turns
    edited or wrote, once each with its `+N −M` added up, newest first, a click opening it in
    the code view; "Tareas", the background tasks, which leave the strip under the list while
    the rail shows them; "Enlaces", the session's links as the sidebar card shows them.
  - Each section folds to its title. "▥" in the session header hides both rails, saved in
    `config.json` as `"chat": {"hide_rails": true}`.
- **Narrow panes.** Without room for the rails they fold away: the tasks go back to their strip,
  the minimap stays, and "▥" opens "En esta conversación" as a 280 px panel beside the list
  (`the_rails_show_at_1920_and_fold_at_1100_where_the_header_opens_a_panel`).

Nothing new sits above the list. Measured the same way as above
(`at_1280_by_800_the_messages_take_most_of_the_chat_area`):

| Window | Chat area | Messages viewport | Column |
| ------ | --------- | ----------------- | ------ |
| 1280x800 | 702 px | 557 px (79%) | 800 px, no rails |
| 1920x1080 | 982 px | 837 px (85%) | 800 px, both rails at 300 px |

### Work kept off each frame

- `Thread::items` keeps its rows and heights until an update, a new measure or a fold changes
  them (`the_rows_are_worked_out_once_until_something_they_read_changes`).
- Each line's markup is parsed once and its pieces reused across frames (`markup::cached`).
- At most 48 decoded pictures are kept; the least recently drawn go first, one still loading
  stays (`PictureCache`).
- Opening a file with the system's program and making the dictation folder run off the
  window's thread.

### The later list, built

- **"trabajó 4 min".** `hangar_chat::model` reads Claude Code's `turn_duration` line into the
  agent turn it closes (`Entry::worked_ms`); a line that arrives after the turn was shown
  redraws it. The turn ends with "trabajó 9 s", "trabajó 4 min" or "trabajó 1 h 5 min".
- **"En cola".** The `queue-operation` lines keep a queue in the conversation
  (`Conversation::queued`), sent in `Update::queued` only when it changed. His waiting messages
  show as chips above the box; notifications Claude Code queues for itself are left out.
- **Minimap.** A 10 px column beside the list, one mark per turn (or per group of turns past
  120), as tall as its turn; his messages in the accent colour, a turn with a failed tool in
  red. A click scrolls to that turn.

### The media panel (T14)

The "🖼" button in the session header opens a 300 px panel beside the turns with everything the
conversation shared, read once from the whole transcript off the window's thread
(`hangar_chat::media::shared`):

- **Capturas.** Pictures pasted into a message or returned by a tool, and picture files a
  message names, in groups: one turn's pictures, or pictures of turns less than 60 seconds
  apart. Each group shows its time, its count, up to eight thumbnails and "Ir al mensaje".
- **Videos, Documentos, Rutas.** The files and folders a message names. A document opens in
  the code view (VS Code outside the worktree), PDFs and office files with the system's
  program, a video in the system's player.
- **The viewer.** A thumbnail, in the panel or in a turn, opens the picture large; Left goes to
  the one before, Right or Space to the next (wrapping), "‹" and "›" do the same with the
  mouse, Esc or a click closes it. A turn draws up to eight thumbnails and "+N más" for the
  rest.

Video plays outside Hangar: an embedded player (`iced_video_player`) needs the GStreamer
runtime installed on Windows, so the panel opens videos in the system's player instead, and
shows no poster frame.
