# Hangar features

A reference of what Hangar does, screen by screen, with the files it writes and its keyboard
shortcuts. The [README](../README.md) covers installing and a first session.

Much of the interface is still in Spanish, so the labels quoted below are the ones on screen.

## What it does

- **A list of your sessions:** the sidebar shows the sessions you started and nothing else.
  Each row carries the state, the agent that runs in it, the title, the project with an icon
  you can change, the branch with a marker when it is the repo's main one, and the pull
  request number with its state. A 🔔 on the row means unread: its agent said something you
  have not opened, or you marked it unread yourself.
- **Unread is yours too:** right click a card and pick `sin leer` under "Marcar como", or press
  `Ctrl+Shift+U` on the session on screen, and the card keeps the bell until you open it again
  or mark it `leída`. Your own mark is written to the config, so it survives a restart, while
  the notifications that also make a session unread live only as long as the app does.
- **Four states:** *trabajando* while the agent works, *te necesita* when it waits for you,
  *listo* when it finished, *en pausa* when you parked it with `Ctrl+Shift+P`. The first
  three are reported by the agent once the [hooks](hooks.md) are installed, and guessed
  from screen activity otherwise. The state moves as well as colours: the dot of a session
  asking for you pulses and its card is tinted, a working one breathes, and the two that are
  not about to change sit still. Typing a prompt does not change it; sending it does.
- **A restart wakes nothing:** the sessions come back with the state their hooks last reported
  and no agent running. Each pane shows "Sesión dormida" until you open it, and then, and only
  then, its conversation resumes with `--resume`. Before this, reopening Hangar started every
  agent at once, which burned tokens on sessions you were not going to read and wiped each
  one's state on the way.
- **The session that needs you:** `Ctrl+Shift+A` goes to the session that most recently asked
  for you, whatever the filters hide.
- **Attention mode** (`Ctrl+Shift+Y`, the toggle above the state filters): the work you have in
  hand, in groups by state, with why it is there in the corner of each card. First *te
  necesita*, then *trabajando*, then *listo*, and inside each group whatever spoke last comes
  first. Answering a session makes it work, which moves it into the middle group. Hangar Next
  reads it as a queue instead: what needs your answer (asking, or a finished reply whose
  footer names something for you), then what works, then what finished unread, then what
  finished and you read; inside each group the session that came in first stays first, and a
  new one is added at the bottom, so activity never reshuffles the list. A session counts when it is working or
  asking for you, whatever its age, or when something was said in it in the last eight hours.
  Pausing a session is how you take it out of the list; paused never appears. The recency comes
  from the conversation's own file, not from the terminal's clock, so a restart does not make
  twelve old sessions look like they all moved three minutes ago. A finished session whose last
  reply ends with the `⏭️ Te necesito para:` footer says on its card what it needs from you
  (*te necesita: probar el login en staging…*) or *no te necesita* when the footer says *nada*,
  instead of *terminó, sin contestar*; the whole reply is in its hover card.
- **The list holds still.** Recency is rounded down to five-minute steps, so everything that
  spoke in the last five minutes keeps the order it was opened in instead of changing places
  every time an agent writes a line. On top of that, no card moves while the pointer is inside
  the list, nor while a hover card is open: the new order is applied when you are done with it,
  and it arrives as a short crossfade instead of a jump.
- **One options button:** grouping (none, state, pull request or project, drawn as headings
  in the list), the five sort modes with attention as the default, which lifts whatever is
  waiting for you by how pressing it is, a filter that takes any number of the four
  states at once plus `sin leer`, which keeps whatever is unread, by a notification or by your
  own mark, whichever state it is in; they are alternatives, so *te necesita*, *trabajando* and `sin leer`
  together show the sessions in either state and the ones holding something unread, and `Todos`
  clears the lot. Then two filters that hide the main branch and detached heads, a searchable
  project filter, the saved views, each with a cross to delete it, and
  **"Quitar la vista y limpiar los filtros"** (`Ctrl+Shift+X`), which puts the list back the way
  it opens: applying a view sets every filter at once, and this is the one way back off it.
  In hangar-next each project of that filter has **"ocultar"**, which leaves it out of the
  list: hiding a few shows everything but them, and the first row then reads "Todos menos N
  ocultos"; a click on it shows every project again. **"Chats libres"**, the conversations
  without a folder, is one more project there, so the list can show only them or everything but
  them. The hidden projects are kept with the filters and with a saved view (`hide_projects`).
  The project filter takes several projects at once: a click on a project adds it to the ones
  shown and a second click takes it out. The first chosen project is saved as `project` and the
  others as `more_projects`, with the filters and with a saved view. The list fits a dozen
  projects before it scrolls. Two `Ctrl+K` entries reach the filters from the keyboard.
  **"Filtrar por proyecto"** lists the projects with a search box: Enter or a click shows that
  project alone, Tab adds it to the ones shown or takes it out, and no other filter changes.
  **"Abrir panel de filtros"** opens the options with the keyboard on their first control: `↑`
  and `↓` change row, Tab and Shift+Tab go to the next and the previous control, Enter does what
  a click does, typing searches the projects and Esc closes.
  The options also filter by pull request (`abierto`, `borrador`, `integrado`,
  `cerrado` or `sin PR`, kept with a saved view and set from a terminal with `hangar filter --pr
  open|draft|merged|closed|none`), each saved view has `↑` and `↓` to change its
  place in the list, a card's right-click menu has **"Fijar arriba"** to keep that session at the
  top (📌, saved in `config.json` under `pinned`; "Desfijar" undoes it), and clicking a count in
  the status bar (`1 te necesita`) shows only that state, a second click shows them all again.
- **One search box, `Ctrl+K`:** your sessions, your saved views, every worktree with no session
  on it, and the commands below, all in the same list. Type a few letters in any order, as in
  the file picker, and Enter goes there: a session is focused, a view is applied, a worktree
  opens a session, a command runs. It costs the agent its own `Ctrl+K`, which is the price of
  having it on that key.
- **Find a session by its links:** each session holds the GitHub pull requests, Jira and Linear
  tickets and Claude artifacts its conversation mentions, read from its Claude transcript every
  few seconds, plus its branch's pull request and ticket keys and whatever an agent attaches
  with `hangar link <url>`. Paste any of them into `Ctrl+K`, whole or short (`#4021`,
  `pull/4021`, `FS-519`, `KEV-115`), and the sessions holding it come first, with the link
  named on the row. Sleeping sessions are found too: the links are saved with the session.
- **Free chats, outside any project:** "Nuevo chat libre" in `Ctrl+K` asks for a name and opens
  a Claude session in its own folder, `~/hangar-chats/<name>`, for work on the machine that
  belongs to no repository. The list groups these sessions under "chats". A chat whose session
  is closed stays in `Ctrl+K` under its name and reopens with its last conversation. The
  folder is plain, never a repository, so worktree and branch commands do not offer it.
  When `~/.claude-accounts.json` names two or more Claude accounts, the box also asks which
  one, with the personal account chosen. A chat of another account lives in
  `~/hangar-chats-<profile>/<name>` and always runs with that account.
- **A worktree in one dialog:** "+ worktree" or `Ctrl+Shift+N` asks for the project from a
  searchable list. Clicking a project creates the worktree and opens a session in it right
  away; Enter does the same with the project already chosen, which is the one the current
  session belongs to. The branch name is optional; an empty one becomes a dated name. "+ agregar proyecto"
  adds a repo without losing the dialog.
- **Choose the Claude account of any new session:** when `~/.claude-accounts.json` names two
  or more accounts, "Nueva sesión", "+ worktree" and the branch box of the picker show the same
  "Cuenta" chips as a free chat. The lit chip is the account the folder rules give (`byPath`,
  then the GitHub organization, then `default`), so doing nothing opens as before. Choosing
  another one runs the session on that account, for example a work worktree on the
  personal account once the work account reaches its usage limit, and Hangar records it,
  so the session wakes on that account later whatever the folder rules say. A session's menu
  also has "Abrir con otra cuenta…": a new session in the same folder on the chosen account,
  with a new conversation, since Claude Code will not resume a conversation of another
  account. From the command line, `hangar new --dir <carpeta> --account <perfil>` and
  `hangar new --project <p> --branch <b> --account <perfil>` do the same; an unknown profile is
  refused with the list of known ones. An agent may pass only its own account, which lets it
  open a folder whose rules give the other one; any other profile is refused as unknown.
- **A session's conversation, outside the window:** `hangar chat` lists the sessions that have
  one and `hangar chat <id> [n]` prints the last `n` turns, read from the transcript Claude Code
  writes rather than from the terminal screen. It is the reader the phone client is built on,
  and the one command that shows the join it needs: a pane knows its session id, and the
  session id finds its conversation in either account's profile.
- **The phone client:** Hangar serves its own web app on `127.0.0.1:4477`, reachable from the
  phone over Tailscale and nowhere else, and just as usable in a desktop browser. It does from a
  phone most of what the window does: the sessions with their filters and search, each one as a
  conversation rendered from its transcript, answering it with text, a photo, a file, a slash
  command or dictation, the keys that answer a terminal prompt, the worktree's files, a ripgrep
  search, editing and saving a file, and the branch's changes, commits and diffs, and starting a
  session or a whole worktree.
  An agent's numbered question is answered with one tap from the list, the lines of a diff take
  comments that go to the agent together, and a session's screenshots, videos and documents are
  in one place. Turned sideways it shows two things at once: the list and a conversation, or a
  conversation and its changes.
  The server is off in a new config: set `"phone": {"enabled": true}` in `config.json` and
  restart `hangard` to turn it on (a config saved by an earlier Hangar already has it on).
  `hangar phone` says whether it is on and prints the link, the token and the `tailscale serve`
  command that publishes it (with `hangard` running, the daemon serves the phone and
  `hangar phone` asks it for the token); the page installs to the home screen from the browser.
  See [the phone client](phone.md).
- **What the agents are running:** "Corridas" lists the tests, builds and installs agents run
  through the machine's queue, which lets one heavy command run at a time: which session runs
  each, whether it waits or runs, for how long, and the memory its processes take now and at
  most, against the queue's estimate, with the machine's memory and processor on top. The
  sidebar's last line (`1 corriendo · 2 en cola · 6,1 GB`) opens it, as do `Ctrl+K` and
  `Ctrl+. x`; `hangar runs [--json]` prints the same. See [runs](runs.md).
- **Several GitHub accounts:** `hangar accounts` lists the credentials it found. For each
  worktree it tries them until one can see the repository and remembers which, so repos
  belonging to different accounts all get their pull request badge.
- **Starting a session:** "+ nueva sesión" or `Ctrl+Shift+T` opens a picker of every worktree
  of every repo, searchable by project, folder or branch. "+ worktree" in it asks for a branch
  name and creates the worktree under `~/orca/workspaces/<repo>/<name>` from the remote
  default branch, then opens a session in it.
- **Session names:** a session shows its custom name, else the title Claude Code sets, else
  "claude". You rename it by clicking the name in the header; an agent renames its own with
  `hangar rename "<name>"`.
- **Window title:** the window is titled after the focused session's place, as
  "Hangar · project/folder" (just "Hangar" with nothing focused), so time trackers that read
  window titles can tell which work is on screen.
- **Lid closed, agents running:** the ☕ button next to the bell (or "Seguir trabajando con la
  tapa cerrada" in `Ctrl+K`) holds a systemd-logind `handle-lid-switch` inhibitor, so closing
  the lid does not suspend the laptop. It starts off every time Hangar opens, and the inhibitor
  ends with the Hangar process, crash included. With `hangard` running, the daemon holds it
  instead, so closing the window does not drop it while agents keep working, and
  `hangar lid on|off` works with no window open; `hangard stop` lets go of it. On Windows it only
  keeps the machine from sleeping for inactivity: closing the lid follows the power options.
- **Closing from the agent:** `hangar close` closes the session the agent runs in, at once and
  with no window. `hangar close --worktree` also closes every session in that worktree,
  deletes the worktree and deletes its branch when git says it is merged or pushed. **It refuses,
  and closes nothing, while the worktree has uncommitted or untracked files or commits missing
  from its upstream** (or from the default branch when it has no upstream); `--force` skips that
  check for when you said the work can go. It also refuses what git itself will not remove: a
  locked worktree always, and one with submodules unless `--force`. The main checkout of a repository is never deleted,
  and the Claude conversation transcript is never touched, so `hangar chat` and
  `claude --resume` still find it.
- **An agent drives Hangar:** from inside a session, `hangar sessions [búsqueda]` lists
  sessions, `hangar show <id|búsqueda>` and `hangar next` put one on screen, `hangar read`
  prints one, `hangar send <id> <texto>` types into one, and `hangar new` opens a fresh session
  in a new worktree, a folder or a free chat, optionally with a first prompt such as
  `/ship KEV-130`. `hangar link <url>` attaches a pull request, ticket or artifact to the
  session it runs in (or with `--session` another one). `hangard` reads each link's title, so
  hangar-next's hover card, Contexto panel and chat show "Fix the order total" instead of
  `pull/4021`, and an artifact opens in its viewer, formatted or as its source. An agent also reads what the window
  shows of another session: `hangar status-of` (its Estado line, what it needs, pull request,
  context and servers; `hangar sessions --detail` for all), `hangar pr`, `hangar events
  [--follow]`, `hangar media`, `hangar tasks`, `hangar review`, `hangar def` and `hangar path`;
  and acts on it: `hangar mark <id> working|needs-you|done`, `hangar snooze`, `hangar wake`,
  `hangar remove-worktree`, `hangar outside <id> code|files|terminal`, `hangar send <id> --file`,
  `hangar views` and `hangar view <nombre> --delete`, and `hangar shot --view diff --session
  <id>`. `hangar new --dir <carpeta> --terminal` opens an empty terminal there, and `--agent
  codex` (or any agent id: `claude`, `gemini`, `opencode`, `qwen`, `kimi`, `aider`,
  `cursor-agent`, `copilot`, `goose`, `amp`, or one added under `"agents"` in `config.json`)
  another agent; those need `hangard`. See [coding agents](agents.md).
  `hangar --help` lists them all. Agents changing the screen take turns, and **your own clicks always win**.
  A session only sees sessions of its own account, whichever agent runs in it. See
  [agent control](agent-control.md).
- **Project icons:** found, or picked. A logo committed in the project is used when there is
  one, otherwise the owner's GitHub avatar, downloaded once. The button on the card sets an
  emoji or a couple of letters by hand, or with "Elegir imagen…" any PNG, JPEG, WebP or SVG of
  up to 1 MB as the project's own logo; an agent does the same with
  `hangar icon <proyecto> --image <archivo>`; "Quitar el logo" in the same box drops it. What
  you pick always beats what was found: your
  logo first, then your emoji, then the committed logo or the avatar. `hangar icon <proyecto>`
  with nothing else goes back to the found one.
- **Hover a card's status line**, the words at its bottom right such as `hace 33 min`, to look
  into the session without leaving the one on screen. The rest of the card opens nothing, so
  the pointer can cross the list freely, and the status line lights up to say it is the part
  that opens. Hovering the card of the session already on screen opens nothing either.
  - A session **running** in its terminal shows **that terminal, live**, beside the sidebar
    and sized to most of the window: it scrolls, and what you type into it goes to that
    session. Moving the pointer into it keeps it open; moving out or pressing `Esc` closes
    it, and that `Esc` is not passed to the agent. The session on screen stays on screen.
  - A session **asleep** (not started since Hangar opened) or whose shell ended has no live
    terminal, so it shows the text card below.
  - Both show a row of **links**: the session's pull requests, Jira and Linear tickets and
    Claude artifacts, up to 12, each one a button that opens it in the browser.
- **The text card** holds what the sidebar cannot fit: the full title, the state, the branch, when the
  agent last moved, the folder, **the last thing said**, a box to answer it, and buttons that
  open the ticket, the pull request and the repository. What it shows depends on what the
  session is doing, and both are rewritten twice a second while the card is open:
  - A session **asking for you** shows its screen, the last eight lines, because the question
    it is waiting on is drawn there and never reaches the transcript. The frame Claude Code
    draws around its prompt is left out; a question it asks inside a box is kept.
  - Every other session shows **the opening of the last message**, read from the conversation
    and drawn the way the conversation pane draws it, with its headings, bullets and code. A
    working agent's screen is a wall of tool output that says nothing about what it is doing;
    what it last said is the thing worth reading from outside.
  - **The box at the foot answers without opening the session.** Enter types the message into
    that session's terminal, the same path the conversation pane and the phone use, and the
    card stays open while there is something written in it. It is a popover rather than a tooltip, so the pointer can travel into it and
  click a link. Ticket links come from `ticket_links` in the config, a prefix mapped to a URL
  with `{key}` in it, such as `"ABC": "https://tracker.example.com/browse/{key}"`. It starts
  empty: a prefix with no entry gets no link rather than a guessed one.
- **The pull request badge is a button**: `#3732` opens the pull request in the browser.
- **Tabs over the main area.** Every live terminal is a tab, and so is every file, patch,
  commit and search. The `+` on the strip starts another Claude Code terminal in the same
  worktree, which is another session and behaves like any other. Opening the same file twice
  focuses the tab it already has; two tabs with the same icon and the same file name grow
  their folder. A tab with unsaved edits carries a dot. **A tab that can only be open once in
  a session is its icon alone**, which is `Commits`, `Rama` and `Buscar`; everything that can
  be open twice keeps its text, because the text is what tells two of them apart. Every tab
  names itself in a tooltip, and a file tab's tooltip is its whole path. `Ctrl+PageDown` and `Ctrl+PageUp` walk the strip, and
  `Ctrl+W` closes the tab on screen unless that tab is a terminal, because an agent needs
  that key to delete a word.
  - **Right-clicking a tab** opens the same menu as right-clicking its card in the list, and
    its last group closes the tab, the others, the ones to its right, or all of them.
    Closing one tab happens straight away, the same as its ×. **A bulk close that would take
    a terminal asks first**, naming the agents, and offers closing only the views instead:
    closing an agent's tab ends the Claude Code running in it.
- **The session as a conversation** (the speech bubble in the session header, or
  `Ctrl+Shift+H`): the same session read as turns instead of as a terminal, in a tab of its
  own, with a box at the bottom that types into that session.
  Both ways of working are live at once: the terminal keeps its shell, its scrollback and its
  agent while the conversation is on screen, and the same key goes back to it.
  - The text is drawn as widgets, not as terminal output: headings, bullets, tables, quotes and
    fenced code with the editor's own colours. Links are clickable.
  - **What the agent thought and ran is closed.** One row says how many tools and thoughts a
    turn had; opening it lists them, and opening one of those shows that tool's arguments as
    formatted JSON and its answer, with a failed tool in red.
  - **Enter sends, Shift+Enter breaks the line**, which is what Claude Code expects. A sleeping
    session is woken first and the message waits for its agent, so it never lands in a shell.
  - **`/` lists the commands and skills** this session takes, Claude Code's own and yours from
    both profiles plus the project's, searchable; picking one puts it in the box. **The clip
    sends a file**: it is copied into Hangar's state folder and the agent is told the path,
    which is how Claude Code reads an image, so deleting the original later changes nothing.
    **Ctrl+V with a screenshot on the clipboard** does the same thing without a dialog;
    anything else pastes as text.
  - The row of keys under the box sends what text cannot: `Esc` to interrupt, a bare `Enter`,
    `⇧Tab` for the mode, the arrows and `Ctrl+C`. They are the same keys the phone offers.
  - **The images a message names are drawn**, up to eight per turn, as one gallery: thumbnails
    that open a viewer with the arrows, Escape to close. A photo sent from the phone, a
    screenshot pasted into the box and a picture the agent took all reach the conversation the
    same way, as a path in what was said.
  - **The microphone dictates** when a local engine is installed, which is `docs/voice.md`:
    click it to record, click it again and the words land in the box, after whatever is
    already written. Nothing leaves the machine and the recording is deleted once it is text.
    Without the engine the button is not drawn.
  - **An agent can show its work.** `hangar shot [archivo.png]` asks the running window to
    photograph itself and prints the path; naming that path in the answer puts the picture in
    the conversation. It is the only capture that works here without a dialog: GNOME refuses a
    screenshot to everything but itself. **The window has to be on screen**: minimised or on
    another workspace it has no frame to hand over, and the request is given up on after ten
    seconds. The picture goes only to Hangar's `shots` folder, the system's temporary folder or
    a session's worktree; any other place is refused with a message saying so.
  - **A file named in a message is a link to it.** `src/view.rs:214` in the text opens that
    file on that line, in the same editor tab the tree opens; a name on its own, `view.rs`, is
    looked for in the worktree. A command, a version or a branch name is not mistaken for one.
  - **Each session remembers which side you left it on.** Switching sessions, and restarting
    Hangar, puts you back on the conversation if that is where you were, and the cursor lands
    in the box instead of in the terminal.
  - It reads the conversation from the end of the transcript and only when the file has moved,
    so a session that nobody is talking to costs one `stat` every half second.

- **The file tree** (`Archivos`, or `Ctrl+Shift+B`) has the pane to itself, so it can be
  expanded as far as the folders go. Every row carries an icon, tinted by language, and what
  git says about the file, marked `M`, `A`, `D` or `?` and coloured, rolled up so a closed
  folder still shows that something inside it moved.
  - **New file, new folder and rename happen in the tree**, in a box on the row, the way VS
    Code asks. `Esc` cancels, clicking away cancels, and a rename preselects the name without
    its extension.
  - **Right click** gives new file, new folder, copy the path, the relative path or the name,
    open a terminal there, search inside that folder, open the containing folder, open the
    file with another application, rename and delete. **`Ver cambios` appears only for a file
    git says changed**, because a patch of an unchanged file is an empty pane.
- **The editor** (`crates/hangar-editor`) has syntax highlighting per
  language from Hangar's own colour scheme, which gives keywords, types, strings, numbers,
  functions and comments each their own colour, and reads a `.env` as a shell script so it is
  not a wall of white text; line numbers, the current line marked, bracket matching, auto indent, smart home
  and backspace, a margin at 100 columns, and undo with `Ctrl+Z`. A bar under the text gives
  the line, the column, how much is selected and the language. One editor per tab, so each
  keeps its own cursor, undo history and unsaved edits.
  - `Ctrl+S` saves. `Ctrl+F` finds, `Ctrl+H` finds and replaces: every match is highlighted
    and counted, `Enter` and the arrows walk them, `Esc` closes. Those keys only belong to
    the editor while an editor is the tab on screen; at a terminal they reach the agent.
  - `F1` or `Ctrl+Shift+O` opens a file by typing part of its path. The match is a
    subsequence, so `aprs` finds `app/parser.rs`; the file name beats the directory and
    consecutive letters beat scattered ones. Opening a file expands the tree down to it.
  - **It notices the agent editing underneath.** When the file changes on disk and the
    buffer is clean, it reloads and keeps the cursor where it was. When there are unsaved
    edits it says so instead, because reloading would throw them away.
- **Following code.** `Ctrl+click` an identifier, or `F12` with the cursor in one, jumps to
  where it is defined. Hovering one shows its signature and the comment written against it:
  a `///` block, a JSDoc, a `#` comment or a Python docstring. The index is built by reading
  the worktree, not by running a language server, so it works in Rust, TypeScript,
  JavaScript, Python, Go and Ruby at once and starts instantly. It finds where a name is
  defined; it does not resolve scopes, so a name defined in several files sends you to the
  search pane with that name already typed.
- **Searching every file** (`Buscar`, or `Ctrl+Shift+F`): results grouped under their file
  with a count, the match in bold, and clicking one opens the file on that line. `Aa`
  distinguishes case, `ab|` matches whole words, `.*` reads the needle as a regular
  expression, and `Incluir` takes a glob such as `*.rs`. Right-clicking a folder in the tree
  searches inside it. It runs ripgrep when the machine has it and `git grep` otherwise.
- **Reading git** from three tabs in the session header:
  - `Cambios` is everything not committed yet: the changed files down the left, the patch on
    the right, the way GitHub Desktop reads. An added line is filled green across the pane, a
    removed one red, and the hunk and file headers carry their own band. An untracked file shows
    as all added lines.
  - `Commits` is the branch's history, newest first, filterable by message or author.
    Opening one shows its files beside its patch.
  - `Rama` is everything this branch changed against the branch it came from, which is the
    pull request before there is one. The base is `origin/HEAD`, or `main` or `master` when
    the repository does not say.
  - All three switch between **`Solo el diff`** and **`Archivo completo`**: the hunks with
    three lines of context, or the whole file with the changes marked inside it.
  - Double-clicking a file in any of those lists opens it in an editor tab.
- **Panel mode** (`Ctrl+Shift+M`, or the button in the sidebar header) hides the terminal
  and shrinks the window to the session list, so Hangar can sit as a strip beside an editor.
  It is as close to "inside the app" as Wayland allows: a client can resize itself but can
  neither embed another application nor place itself, so tiling the two is one keystroke in
  the compositor and holds from then on.
- **The editor beside the session:** the header of the session on screen carries `Código`
  and `Carpeta`, and `Ctrl+Shift+E` does the same. Each worktree keeps **one** VS Code
  window: the command is plain `code <folder>`, which focuses the window already open on
  that folder instead of making another. VS Code cannot be drawn inside Hangar, because
  Wayland does not let one application render into another's window, so the two stay side by
  side and Hangar only makes sure the right folder is in front.
- **Notifications:** a bell appears in the sidebar header when an agent reports something you
  may have missed, with the unread count. It lists what happened, newest first, and clicking
  an entry goes to that session and marks it read. The same thing is sent to the desktop, so
  it reaches you with Hangar behind another window, and clicking that brings the window up on
  the right session. Only two things notify: a session that starts asking for you, and one
  that finishes while you are looking at another.
- **Right click a card** for: open in VS Code, the file manager or a terminal; copy the
  worktree path or the branch name; mark the session as any of the four states; update the
  worktree by fast-forwarding onto the remote default branch; close the session; delete the
  worktree, after a
  confirmation naming the project, the branch and the folder; and remove the project from
  Hangar. Deleting goes through `git worktree remove`, which refuses a worktree holding
  uncommitted or untracked work, and the branch itself is never deleted.
- **`hangar-next --screenshot <file.png> <seconds>`** opens the window, saves a picture of it
  and quits; `--open <n>` and `--view <what>` open a session, a dialog or a mode first
  (`hangar-next --help` lists them). It is how the interface gets looked at from a script, which
  is the only way to catch a view that draws wrong.
- **Shift+Enter breaks the line** instead of sending the prompt. A terminal sends the same
  CR for Enter with or without Shift, so Hangar turns Shift+Enter into the LF that Claude
  Code reads as a newline. This is what `/terminal-setup` does for iTerm2 and VS Code.
- **Automatic names:** with the [hooks](hooks.md) installed, a session takes its name
  from the first prompt sent in it, preferring a ticket key like `ED-1965` or a `#45`. It
  names a session once and never overwrites a name you or the agent set.
- **Restore:** open sessions come back when Hangar starts, each resuming its own
  conversation with `claude --resume <id>`, because a hook tells Hangar which Claude Code
  session runs in which pane. A session that never reported one falls back to
  `claude --continue`.
- **Pasting an image** works with `Ctrl+Shift+V`: Hangar writes the clipboard image to a file
  under `~/.local/state/hangar/clips/` and types that path, which Claude Code reads. Plain
  `Ctrl+V` goes to Claude Code itself and needs `wl-clipboard` installed to find an image.

## The session daemon

`hangard` keeps every terminal running whether a window is open or not (see
[the design](daemon.md)). To try a build without touching the installed app's data, give it
a profile folder with a copy of the real config, and start the window with the same profile:

```bash
./target/release/hangard import --profile ~/hangard-trial
./target/release/hangard --profile ~/hangard-trial &
./target/release/hangar-next --profile ~/hangard-trial
```

The daemon is the only writer of `config.json`; the window's filters, views and other settings
reach the file through it.

Stop the daemon with `hangard stop` (add `--profile <dir>` for a profile's). It refuses while a
session is awake, since stopping ends its program; `hangard stop --force` saves `config.json`,
ends them and leaves each one asleep, its conversation resumable on the next start.

## The code view in hangar-next

`hangar-next` shows a session's worktree as code in the session's pane, in place of its
terminal: the explorer, editor tabs, folder search, commits and the "Revisión" view of what the
session changed. `Ctrl+Shift+B`, `Ctrl+3` or the header's `▤` opens it, and ``Ctrl+` ``,
`← Volver` or the mouse's back button returns to the mode it was opened from, the conversation
or the terminal. Its keys are VS Code's:

| Keys                        | Action                                                   |
| --------------------------- | -------------------------------------------------------- |
| `Ctrl+P`                    | Go to a file by name; `:42` a line, `@` a symbol, `#` a symbol of the project, `>` commands |
| `Ctrl+T`                    | A symbol anywhere in the worktree (`#` in the same box)  |
| `Ctrl+B`                    | Hide or show the side panel; drag its edge to resize it  |
| `F1` / `Ctrl+Shift+P`       | Command palette                                          |
| `Ctrl+Shift+F`              | Search every file of the worktree; "Reemplazar…" replaces across them |
| `Ctrl+Shift+E`              | The explorer (`j`/`k`, `l`/Enter, `h`, `y` while it has the focus) |
| `Ctrl+Shift+G`              | "Revisión": what the session changed, with "Visto" marks |
| `Ctrl+Shift+B`              | Show or hide the code view and its file tree             |
| `Ctrl+Shift+D`              | "Revisión" of what is not committed yet; `a` (or "Preparar este bloque") stages the hunk under the cursor, and "Preparados" lists what is staged, where `a` unstages |
| `Ctrl+Shift+L`              | The branch's commits                                     |
| `Ctrl+Shift+K`              | "Revisión" of the whole branch, as a pull request        |
| `F12` / `Alt+F12`           | Go to the definition, or peek it under the line          |
| `Ctrl+F12` / `Shift+F12`    | Implementations, references                              |
| `F2`                        | Rename the symbol in every file                          |
| `Ctrl+Shift+O`              | The file's symbols                                       |
| `Alt+Left` / `Alt+Right`    | Back and forward through jumps, across files; with none left, Alt+Left leaves the code view |
| `Ctrl+Tab` / `Ctrl+W`       | Next file tab, close the tab                             |
| ``Ctrl+` ``                 | Back to the mode the code view was opened from           |

The language features come from the language servers `hangard` runs for the worktree
(`typescript-language-server`, `rust-analyzer`). With none installed, F12, the hover card and
`#` use Hangar's own name index of Rust, TypeScript, JavaScript, Python, Go and Ruby files,
and the status line says which server to install when the index does not know the name.
Resting the pointer on a name shows its hover card.

The explorer's right click offers "Archivo nuevo", "Carpeta nueva", "Ver cambios" (changed
files), "Copiar ruta", "Copiar ruta relativa", "Copiar nombre", "Duplicar", "Abrir terminal
acá", "Buscar en esta carpeta", "Abrir la carpeta contenedora", "Abrir con otra aplicación",
"Renombrar" and "Borrar" (which asks first); its header has new file, new folder, "Plegar
todo" and "Volver a leer la carpeta y git". Open folders and the panel's width are kept in
`<state>/hangar-next/explorer.json` and `code-view.json`. "Revisión" switches between "Solo
el diff" and "Archivo completo".

## One hangar-next window per profile

Starting `hangar-next` while its window is already open for the same profile brings that
window to the front, out of the taskbar if it was minimized, and exits. Options such as
`--open 2` or `--view chat` run in the open window. A run with `--screenshot` and one started by
an agent open a window of their own. Each profile (`--profile`, `HANGAR_PROFILE`) has its own
window.

## Views as tabs, side by side, and two panes in hangar-next

A session's views are tabs of its pane, after the session's own tab: "Terminal",
"Conversación", "Código" (the explorer and the open files), each "Revisión" ("Sin
commitear", "Rama", "Preparados", "Esta sesión"), "Commits" and each commit opened from
it. The activity bar, the header's buttons and their keys (`Ctrl+Shift+D`, `Ctrl+Shift+L`,
`Ctrl+Shift+K`) open the view's tab, or go to it when it is open. A click shows a tab,
`Ctrl+PageDown` and `Ctrl+PageUp` walk the strip (the worktree's other terminals included),
`Ctrl+W` or a middle click closes a view (never the terminal), and each session keeps its tabs
while the window runs. `Alt+Left` and `Alt+Right` walk the views a session went through, tabs included.

Two views side by side: drag a tab to the left or right third of a pane (the middle third
shows it in that pane), or right-click it for "Dividir a la derecha", "Dividir a la
izquierda" and "Abrir en el otro panel". The two can be views of one session (its terminal
beside its "Sin commitear") or of different sessions, and the divider between them drags.

"Abrir al lado", like VS Code's "split right", sends what a pane shows to the pane beside it:
the button of that name in every pane's header, `Ctrl+.` `w` `o`, or "Abrir al lado" in
`Ctrl+K`. With one pane it splits the main area and opens the tab on the right; with two it
shows the tab in the other pane. It works for every view tab (terminal, conversation, code,
each review, commits, artifacts) and for the open document or artifact: the viewer moves to
the side pane and the first pane shows its session again. The document's tab also drags to a
pane's edge like a view tab. Closing the pane that holds the document closes the document.

Two active panes: `Ctrl+\` or the header's split icon (Lucide `columns-2`) splits the main
area, and each pane shows any session, both live and both taking keys when clicked. With two panes the header offers
"Fijar": a pinned pane keeps its session, and the list, `Ctrl+K` and the attention keys open
theirs in the other pane. Each pane has an "×" at the right of its header (an empty pane, a
"Cerrar este panel" button) that closes it, as does `Ctrl+.` `w` `q`; its session keeps running. The panes, their sessions, the view each one shows, the open document, the pin and the
focused pane are kept in `<state>/hangar-next/window.json`.

Each pane lays itself out for its own width. Under 900 px the header drops the folder; under
560 px it also drops the branch and folds its buttons into the "more" icon (`ellipsis`), view
tabs keep only their icon (except the one on screen), the code view shows its side panel or the editor, the review hides
its file tree, and a diff under 640 px wide draws in line instead of side by side.

## Modes and focus in hangar-next

Each session shows as one of three modes: its terminal, its conversation or its code. Each
session remembers the modes it went through, so going back returns to where it was, as in a
browser. The activity bar's terminal, message and folder-tree icons switch modes and mark the
one on screen. hangar-next draws its icons from Lucide, the line set T3 Code uses
(`docs/ui.md`, "Icons and controls").

| Keys                          | Action                                                  |
| ----------------------------- | ------------------------------------------------------- |
| `Ctrl+1` / `Ctrl+2` / `Ctrl+3` | Terminal, conversation, code                           |
| `Alt+Left` / `Alt+Right`      | The previous or next mode (in the code view they walk its jumps) |
| Mouse back / forward buttons  | The previous or next mode, also from the code view      |
| `Ctrl+Shift+Z`, header focus icon | Focus mode: only the session, no list, activity bar or header; again, or `Esc` in the code view, leaves |
| `F6`                          | The keyboard on the session list: `Tab`/`Shift+Tab` or arrows move, `Enter` opens, `m` or `Shift+F10` its menu |
| `F1` / `Ctrl+Shift+O`         | At a terminal or the conversation: open a file of the session by name, in its code view. Inside the code view they stay its command palette and the file's symbols; `Ctrl+P` opens a file there |

`Alt+Left` and `Alt+Right` no longer reach a terminal program; `Ctrl+Left` still moves by word.
In the conversation and the code view the session header is one short row, with the branch and
the folder in the name's tooltip. iced, the toolkit hangar-next draws with, has no screen reader
support yet.

## Watching the browser a session drives

When Claude drives a browser with Playwright, the session header's globe (or leader `v`) shows
that browser live in the session's pane, "Navegador": a row of its tabs, the shown tab's title
and address, "Ver la ventana" to bring the real window forward, and "Cerrar" to go back. It
only watches; the picture takes no clicks. It streams at most ten pictures a second and only
while it is on screen, so a closed view or a minimized window costs nothing.

Hangar starts and ends no browser. The daemon finds the Chromium, Chrome or Edge that the
session's programs started and reads its DevTools port. Playwright drives its browser over a
pipe, which has no port, so the view needs "Ver el navegador de los agentes" in Opciones
(`"browser_view": true` in `config.json`, off by default). With it on, sessions started from
then on get `PLAYWRIGHT_MCP_CONFIG` pointing at `<state>/playwright-mcp.json`, which adds
`--remote-debugging-port=0` to the browser the Playwright MCP server launches. It is off by
default because that port takes commands from any program on this machine while the browser
runs. A `PLAYWRIGHT_MCP_CONFIG` you set, or a `--config` on the server's command line, wins.
See [browser-view.md](browser-view.md).

## How much hangar-next costs at rest

With nothing changing, hangar-next redraws only once a second while a dot in the list pulses
("trabajando" or "te necesita"), the "No molestar" countdown runs or a dictation records, and
once every 30 seconds otherwise. In the background its dots sit still; minimized it does not
wake at all. Terminal output is drawn once per frame the screen shows (60 a second on a 60 Hz
screen, 120 on a 120 Hz one; on Linux it assumes 60), at most 60 behind other windows and 4
while minimized. It draws with the high-performance GPU where a laptop has two (`WGPU_POWER_PREF=low` picks
the integrated one), presents in mailbox mode on Windows (`ICED_PRESENT_MODE` overrides it),
runs at above normal priority on Windows, and leaves multisampling off (`HANGAR_MSAA=1`). `HANGAR_FRAME_LOG=1` logs every update or view over 16 ms.
[performance.md](performance.md) has the measurements and how to run them.

## The terminal in hangar-next

The leader key is `Ctrl+.`; the guide at the bottom lists what follows it.

| Keys                        | Action                                                   |
| --------------------------- | -------------------------------------------------------- |
| `Ctrl+Shift+F`, leader `/`  | Find in the terminal's scrollback; `Enter` walks up, `Esc` closes |
| leader `b`                  | Search every file of the worktree (`Ctrl+Shift+F` outside a terminal) |
| leader `x`                  | Open "Corridas": the tests and builds agents run, their time and memory |
| leader `j`                  | Open or close "Subagentes" beside the conversation on screen (from the terminal it switches to the conversation) |
| `Alt+1` .. `Alt+9`          | Reach the program in the terminal, as readline's `Alt+digit` does |
| `Ctrl` over a link          | Underlines it; `Ctrl+click` opens it                     |
| `Ctrl+click` on a path      | Opens the file in the session's code view at its line    |
| `Ctrl+Shift+click` on a path | Opens it in VS Code; a file outside the worktree always goes there |
| `Win+.`, an input method    | The emoji panel and composed text reach the program      |
| `Ctrl+Shift+J`, leader `o`  | Letters over every link on screen; type one to open it, with `Shift` to copy it |
| `Ctrl+Up`, `Ctrl+Down`      | The previous or next prompt the shell marked (OSC 133), or your previous or next message in Claude Code; on full-screen programs the keys are theirs |
| Right-click on a command    | "Seleccionar la salida" or "Copiar la salida" of the command under the pointer |
| `Ctrl+V`, `Shift+Insert`, "Pegar", a drop | A picture (a screenshot, or image files copied in Explorer or the file manager) shows in Claude Code as `[Image #N]`; a PDF or any other file arrives as an `@"path"` mention Claude Code reads when you send. A plain shell gets the paths typed |

Claude Code makes a picture `[Image #N]` only when its path arrives inside a bracketed paste,
so for a Claude Code session at its prompt hangar-next pastes the quoted paths that way
(pictures are `.png`, `.jpg`, `.jpeg`, `.gif` and `.webp`). A clipboard picture is first saved to
`<state>/clips/<ms>.png`. Several files in one paste or copy all go at once.

The shell a session keeps (bash, Git Bash or PowerShell) marks its prompts and commands by
itself: Hangar's start script adds the hooks after your own `~/.bashrc` or profile, appending
to a `PROMPT_COMMAND` you set instead of replacing it.

A wheel notch scrolls the scrollback three rows, gliding there over 150 ms instead of jumping,
in chat mode too; the code view and the review move a row at a time. A touchpad moves by
pixels as it always did, and a full-screen program that takes the mouse still gets one wheel
report per notch.

A bell from a session you are not typing in turns its tab and header amber for a moment. Text
always keeps a contrast of 4.5 to 1 with its background, and `->` or `!=` show as the two
characters they are.

A path in the conversation opens in the code view the same way, and a Claude artifact link in it
opens the artifact viewer. The viewer is a tab after the pane's terminals: "Formateado" or
"Código" (the source, read-only and coloured by its type, HTML and Markdown included, with
selection, find and copy), closed with its `×`, `Ctrl+W` or `Esc`. A link to a Markdown or
HTML file (`docs/plan.md`, with no line number) opens in the same viewer, formatted, with
"Código" for its source and "Abrir en el editor" to edit it.

Every session has an **Artifacts** tab that lists its artifacts and the Markdown and HTML
documents it wrote or linked, by their titles; a row opens the viewer. It opens from the
activity bar's document icon, the session header's document icon, `Ctrl+. a`, `Ctrl+K`
("Artifacts de esta sesión", or a document's title), and "Ver todos en su pestaña" under
"Artifacts" in the conversation's right rail, which lists them too, and from typing
`/artifacts` in the conversation's box, which in chat mode opens this tab instead of Claude
Code's own picker. A session with none says how they appear. A turn that published an
artifact also shows it under its text, as a chip with its title that opens the viewer.

In the code view, a Markdown file has **"Vista previa"** in the bar above it, or
`Ctrl+Shift+V`, as in VS Code: the file formatted beside the source, following unsaved edits,
or "En lugar del código". An HTML file opens in the viewer instead.

## Chat mode in hangar-next

Paths in a conversation are read by the same parser as the terminal's: `src/a.rs:42:7`,
`src/a.rs(42,7)`, a range `src/a.rs:10-20` (opened at its first line), Git Bash's
`/c/Users/...` and `~/...`.

Claude Code writes a session's transcript at its first prompt, so until then the conversation
says "Esperando a Claude Code…". The phone and `hangar chat` say the same
during a session's first half hour, and "no encontré la transcripción" after.

| Keys                     | Action                                                     |
| ------------------------ | ---------------------------------------------------------- |
| `Ctrl+F`                 | Find in the conversation; a hit opens the folds holding it |
| `Alt+Up` / `Alt+Down`    | Previous or next message of yours                          |
| `Ctrl+E`                 | Fold the turn under the pointer, or open it again          |
| `Ctrl+C`                 | Copy what is selected, code lines as written               |
| Hold `Space` in the box  | Dictate with Claude Code's voice mode (`/voice` in hold)   |
| `Esc`                    | Clear the selection and close a popover                    |
| `Up` / `Down`, empty box | Your earlier messages, newest first                        |
| `1`…`9`, empty box       | Pick an option of a question Claude Code waits on          |
| `←` / `→` or `Space`     | In the picture viewer: the one before, the next            |

When Claude Code waits on a permission, a question or a plan in its terminal, the conversation
shows it above the box with its choices ("Permitir", "Permitir en esta sesión", "Rechazar";
the options; "Aprobar el plan") and a click types the key the terminal offers. Code blocks
have "Ajustar" and "Copiar" and the editor's colours; "Editar" under your message sends it
again through `/rewind`, "Bifurcar" under an answer starts a copy of the conversation in a new
session, and "Push" in the right rail pushes the branch. `docs/chat-experience.md` describes
each piece.

A message of 24 lines or more shows its first 12 and "Mostrar todo (N líneas)"; a code block
of more than 20 lines shows its first 12 and "Mostrar todo el código (N líneas)". Set
`"chat": {"density": "compacta"}` in `config.json` for less padding and the footer and the
background strip on one row; `"cómoda"`, the default, keeps them apart.

- **The reading column.** Messages and the box share one centred column of at most 768 px of
  text; on a narrow pane it fills it with 16 px on each side.
- **The rails beside it**, when each side has room for 240 px: "Tus mensajes" on the left lists
  the first line of each of your messages (a click goes there, the one in view is marked), and
  "En esta conversación" on the right lists the files the conversation changed with `+N −M`
  (a click opens the code view), the background tasks and the session's links. Sections fold.
  **The side-panel icon in the chat header** hides or shows them, saved as
  `"chat": {"hide_rails": true}`;
  on a pane too narrow for the rails it opens "En esta conversación" as a panel instead.
- **The picture icon in the chat header** opens the media panel: the conversation's screenshots in groups,
  its videos, documents and paths. Pictures open in the viewer; videos in the system's player.
- **The sparkles icon in the chat header**, or leader `j`, opens "Subagentes" on the right: one
  card per subagent of the session, drawn like the session cards, running ones first. Each card
  shows its name (the `name` its `Agent` call gave it, else its description), its type, whether
  it is working ("trabajando 3 min") or ended ("terminó en 12 min"), what it does now ("Bash ·
  cargo test", "Read · app/chat.rs") or the first line of its report, and how many tools it
  ran. A click opens its conversation, headed by its type and name. The session's background
  commands are listed under them. Each conversation remembers whether it is open while Hangar runs.
- **Resting on a name in code** such as `follow_poll` shows its signature and definition,
  found in the files the turn touched; a click opens it.
- **The keyboard icon beside the box** shows the keys for the agent (Esc, Enter solo, ⇧Tab,
  arrows, Ctrl+C). "Responder" under an answer quotes it into the box.
  **"Enviar"** with its arrow sends what the box holds, as Enter does.
- **The box** has its own line, about three lines tall and growing with the text; the button
  beside the keyboard makes it tall to read a long prompt. Pasted pictures show in it, larger
  while the pointer rests on one, and a click opens the viewer.
- **Holding Space in the box** dictates through Claude Code's own voice mode, with the box
  empty or with a prompt half written: Hangar sends the held key to the terminal, shows what
  Claude Code hears, and puts the text at the cursor when it settles, clearing the terminal's
  line. A tap still types its space. Run `/voice hold` once in Claude Code.
- **Text you pasted** shows as a "pegado" block, and a skill you ran as the command you typed.
- **A Claude Code session opens as its conversation**, also when its conversation id or the
  config reach the window after the session is on screen. Switched to its terminal, it opens
  there next time too; `"chat": {"default_view": "terminal"}` in the config opens every session
  in its terminal instead (`"chat"`, the default, opens the conversation; the older
  `"terminal_first": true` still means the terminal). A shell, or an agent whose conversation
  Hangar cannot read yet, stays a terminal. Until Claude Code writes the first message, the
  conversation says "Esperando el primer mensaje…".
- **A file a message names** is looked for in the session's folder and then under the folders
  the same message names; a click asks where it opens: Hangar, VS Code, Orca or the system.
- **GitHub, Linear, Jira and ClickUp links** read as what they point to (`owner/repo#153`,
  `ENG-42`) and show again under the message as chips with the site's mark.
- **Your messages are bubbles on the right**; the agent's answers are plain text. All the work
  of one agent turn (tool calls, thoughts, the messages between them) folds into one row,
  "Trabajó 1m 36s ›", above the answer; while the turn runs it reads "Trabajando 12s…".
- **Under the newest answer**, and under any answer the pointer is over: "Copiar",
  "Responder" (quotes the answer into the box) and its time.
- **What you send shows at once**, marked "enviando…", until Claude Code writes it to the
  transcript. Messages Claude Code has not taken yet wait as "En cola" chips, and a minimap
  beside the list marks your messages and failures; a click on it jumps there.
- **"Chat | Terminal"** in the session header switches the session between its conversation
  and its terminal (`Ctrl+2` / `Ctrl+1`); the header names the project before the title.
- **"En esta conversación"** starts with the branch, how far it is from origin ("Cambios vs
  origin: 3 adelante · 0 atrás de main · 2 archivos sin commit") and "Abrir en VS Code".
- **Before the transcript exists** the conversation says "Iniciando Claude Code…"; after
  10 s, "Claude Code espera en la terminal" with "Ver la terminal".

## Shortcuts

| Keys                     | Action                            |
| ------------------------ | --------------------------------- |
| `Ctrl+Shift+T`           | Open the new-session picker       |
| `Ctrl+Shift+N`           | New worktree in the current repo  |
| `Ctrl+Shift+R`           | Rename the current session        |
| `Ctrl+Shift+P`           | Pause or resume the current session |
| `Ctrl+Shift+E`           | Open the current session in VS Code |
| `Ctrl+Shift+M`           | Panel mode: shrink to the session list |
| `Ctrl+Shift+B`           | Show or hide the file tree        |
| `Ctrl+Shift+F`           | Search every file in the worktree |
| `Ctrl+Shift+D`           | What is not committed yet         |
| `Ctrl+Shift+L`           | The branch's commits              |
| `Ctrl+Shift+K`           | The whole branch, as a pull request |
| `F1` / `Ctrl+Shift+O`    | Open a file by name, fuzzy        |
| `F12` / `Ctrl+click`     | Go to where a name is defined     |
| `Ctrl+S` / `Ctrl+Shift+S`| Save the file in the tab on screen |
| `Ctrl+F` / `Ctrl+H`      | Find, or find and replace, in the file |
| `Ctrl+PageDown` / `Up`   | Next or previous tab              |
| `Ctrl+\`                 | Two panes side by side, hangar-next |
| `Ctrl+W`                 | Close the tab on screen (not a terminal) |
| `Ctrl+Shift+W`           | Close the current session         |
| `Ctrl+Shift+A`           | Jump to the session that needs you |
| `Ctrl+Shift+Y`           | Attention mode: only what is waiting for you |
| `Ctrl+Shift+H`           | The session as a conversation, and back to its terminal |
| `Ctrl+Shift+I`           | Open the notification list         |
| `Ctrl+Shift+U`           | Mark the current session unread, or read |
| `Ctrl+K`                 | Search sessions (also by PR, ticket or artifact), views, worktrees and commands |
| `Ctrl+Shift+X`           | Quit the view and clear every filter |
| `Esc`                    | Close a modal, a hover card, the live preview or the find bar |
| `Ctrl+Shift+Up` / `Down` | Previous or next session           |
| `Ctrl+Shift+C`           | Copy                              |
| `Ctrl+Shift+V`           | Paste, writing a clipboard image to a file |
| `Shift+Enter`            | Newline instead of sending the prompt |
| `Ctrl+B`                 | Show or hide the sidebar          |
| `Ctrl+=` / `-` / `0`     | Zoom the whole window in, out or back to 100 %, kept for the next start |
| `F11`                    | Full screen                       |
| `Ctrl+Shift+Z`           | Focus mode, hangar-next only      |

## Files Hangar writes

- `~/.config/hangar/config.json`: repos, workspaces folder, launch command, font, project
  icons, `logos` (the picture picked for each project), ticket link templates, saved views, `pinned` (the sessions pinned to the top of the list), the current filters, the open sessions (with each
  one's links under `links`: `attached` by `hangar link`, `found` in its transcript, and how
  many bytes of the transcript were read) and the phone client's port and token. Edit it by hand to remove a repo or change the command.
  `chats_dir` is where free chats live, `~/hangar-chats` when it is absent.
  `"terminal": {"allow_clipboard_write": true}` lets programs in a session set the clipboard
  with OSC 52, as `tmux` and `nvim` do over SSH; it is off by default, so terminal output cannot
  replace what you copied. hangar-next applies it whenever it loads the config.
- `~/.config/hangar/logos/<project>-<hash>.png`: each picked logo, re-encoded as a square PNG of
  at most 128 pixels, so the original file can move or go away.
- `~/hangar-chats/<name>/`: one folder per free chat, created by "Nuevo chat libre". Deleting a
  folder removes the chat from `Ctrl+K`; its conversation stays in Claude's own history.
- `~/.local/state/hangar/hangar-next/crash.log`: every panic of hangar-next, with its time,
  thread, place and backtrace; `hangar-next.log` beside it holds what the window says when it
  was started without a console (Windows). `window.json` keeps the window's size, the list's
  width and focus mode, and `modes.json` the sessions left in the code view. `starting`
  exists while a window is in its first 30 seconds; found at the next start, it means that
  run died while opening, so the window keeps a copy of `window.json` as
  `window.json.crash-<seconds>` (the newest three are kept) and opens with one pane. `gave-up` holds why the window was not
  reopened after crashing three times in a minute, shown and deleted at the next start.
- A plain launch of `hangar-next` keeps a second `hangar-next` process that waits on the
  window and reopens it one second after a crash (not after a normal close, a kill or a logoff),
  holding `window.lock` beside `window.json` so a second launch waits for it. Setting
  `HANGAR_NEXT_SUPERVISED=1` runs the window without it; `--screenshot` runs never have one.
- `~/.local/state/hangar/rename/<pane-id>`: written by `hangar rename`, read and deleted by
  the app within half a second.
- `~/.local/state/hangar/close/<pane-id>`: written by `hangar close`, holding `session`,
  `worktree` or `worktree force`. The app deletes it and acts on it within half a second.
- `~/.local/state/hangar/close-reply/<pane-id>`: the app's answer, `ok` or `refused` on the
  first line and the reason after it. `hangar close` reads and deletes it.
- `~/.local/state/hangar/status/<pane-id>`: written by `hangar status`, read twice a second.
  See [hooks](hooks.md).
- `~/.local/state/hangar/claude-session/<pane-id>`: written by `hangar session-id`, so a
  reopened pane resumes the same conversation.
- `~/.local/state/hangar/control/`: the channel agent commands use. `sessions.json` is the
  list of sessions the window rewrites when it changes and every 5 seconds; `requests/` and
  `replies/` hold one file per command waiting on the window; `accounts/<pane-id>` records the
  Claude account of a free chat or worktree session an agent opened. See [agent control](agent-control.md).
- `~/hangar-chats/<name>/`: the folder of each free chat of the personal account; another
  Claude account's chats live in `~/hangar-chats-<profile>/<name>/`.
- `~/.local/state/hangar/hangard.sock` (Linux): the daemon's socket; on Windows it listens on the
  named pipe `\\.\pipe\hangard-<user>`. A profile's daemon uses `<profile>/state` instead,
  and on Windows a pipe name with a hash of that folder.
- `~/.local/state/hangar/start/<pane-id>.sh` or `.ps1` (Windows): the script a session's shell
  reads when it starts.
- `~/.local/state/hangar/clips/<timestamp>.png`: images pasted with `Ctrl+Shift+V`.
- `~/.cache/hangar/icons/<owner>.png`: GitHub avatars used as project icons.
- `~/.local/state/hangar/runs.json`: the last 50 finished runs of the machine's queue, newest
  first, so "Corridas" keeps them across restarts. The queue's own folder,
  `~/.cache/claude-heavy-queue` or `HEAVY_QUEUE_DIR`, is only read. See [runs](runs.md).

## More documentation

- [Architecture](architecture.md): how the code is organized and how state flows.
- [Agent control](agent-control.md): the commands an agent runs to list, show, read, type
  into and start sessions, how they take turns on the screen and how accounts stay apart.
- [Hooks](hooks.md): how an agent reports its real state, and why guessing is not enough.
- [Runs](runs.md): the heavy commands agents run, how Hangar follows them and their memory.
- [The phone client](phone.md): the page it serves, how to reach it over Tailscale and how
  a message from the phone ends up in a terminal.
- [Interface](ui.md): how the window is styled, how to photograph it, and the widget
  traps that cost a release each.
- [Decisions](decisions.md): why the stack and the main mechanisms are what they are.
- [Roadmap](roadmap.md): known gaps and planned work.
