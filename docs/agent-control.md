# Driving Hangar from a session

This page is for an agent running inside a Hangar session. It lists the commands that let you
start other sessions, find them, put one on the user's screen, read it and type into it, so he can
say "lanzá estos tres tickets con `/ship`" or "llevame a la siguiente conversación" and you do
it without him touching the window.

Every command is the `hangar` binary on `PATH`. A command knows who is asking by looking for the
`claude` process above it in the process tree, as the accounts section below explains. All of
them need Hangar running: `hangard`, or the window when it runs without the daemon. A few
need a window on screen and say so when there is none.

## The commands

| Command | What it does |
| ------- | ------------ |
| `hangar sessions [búsqueda]` | Lists sessions: id, name, project, state, why it waits for the user, folder. `▶` marks the one on screen. |
| `hangar show <id\|búsqueda> [--wait s]` | Puts that session on screen, after waiting its turn. |
| `hangar next [--wait s]` | Puts on screen the session that most needs the user now, and prints which one. |
| `hangar read <id\|búsqueda> [n] [--screen]` | Prints the last `n` turns of its conversation (10 by default), or with `--screen` the last `n` lines of its terminal (40 by default). |
| `hangar send <id\|búsqueda> <texto...> [--no-enter]` | Types the text into the session and submits it; `--no-enter` only types it. A sleeping or still starting session gets it once Claude Code is ready, by the same rules as `new --prompt`. |
| `hangar new ...` | Opens a fresh session and prints its id. See below. |
| `hangar projects` | Lists the projects Hangar knows: name and folder. |
| `hangar add-project <carpeta>` | Adds a git repository to those projects, like the `+ repo` button. |
| `hangar remove-project <proyecto>` | Takes a project off the list. Nothing on disk is touched. |
| `hangar icon <proyecto> [emoji\|letras \| --image <archivo>]` | Changes a project's icon, or with `--image` makes a PNG, JPEG, WebP or SVG of up to 1 MB its logo; with neither, goes back to its own. |
| `hangar pause` / `hangar resume <id\|búsqueda>` | Pauses a session, or takes it out of pause. |
| `hangar mark <id\|búsqueda> read\|unread\|working\|needs-you\|done` | Marks a session and its notices read, the session unread, or gives it a state until its agent reports another. |
| `hangar snooze <id\|búsqueda> <30m\|2h\|hh:mm\|off>` | Puts a session off until then, or brings it back. |
| `hangar wake <id\|búsqueda>` | Starts a sleeping session; its conversation resumes. |
| `hangar remove-worktree <id\|búsqueda> [--force]` | Closes the sessions of another session's worktree and deletes it, with the checks of `hangar close --worktree`. |
| `hangar outside <id\|búsqueda> code\|files\|terminal` | Opens a session's folder in VS Code, the file manager or a terminal. |
| `hangar rename-session <id\|búsqueda> <nombre...>` | Renames another session. |
| `hangar close-session <id\|búsqueda> [--wait s]` | Closes another session, after waiting its turn. Only a finished or sleeping one. Its worktree and conversation are kept. |
| `hangar update <id\|búsqueda>` | Fast-forwards the session's worktree onto the default branch. |
| `hangar open <id\|búsqueda> <archivo[:línea]> [--wait s]` | Puts the session on screen with one of its files open. |
| `hangar diff <id\|búsqueda> [archivo] [--branch] [--wait s]` | The same with its uncommitted changes, one file's, or everything its branch changed. |
| `hangar filter [opciones]` | Filters the session list; with no option, clears the filters. |
| `hangar view <nombre> [--save\|--delete]` | Applies a saved view, saves the filters in use under a new name, or deletes one. `hangar views` lists them. |
| `hangar lid on\|off` | Keeps the machine awake with the lid closed, or stops. |
| `hangar sessions --detail`, `hangar status-of <id\|búsqueda>` | Adds each session's Estado line, what it needs, its pull request, context and local servers. |
| `hangar path <id\|búsqueda>` | Prints the folder a session works in. |
| `hangar pr <id\|búsqueda>` | Prints a session's pull request, its checks and the failing ones. |
| `hangar events [--since 30m\|hh:mm] [--follow] [--wait s]` | Prints what sessions asked, finished and changed, the last hour by default; `--follow` waits for the next ones instead of polling. |
| `hangar media <id\|búsqueda>` | Lists the images and documents a session's conversation shared. |
| `hangar tasks <id\|búsqueda>` | Lists a session's subagents and background commands. |
| `hangar review <id\|búsqueda> [--base session\|uncommitted\|branch]` | Lists what a session changed, file by file, and which files are marked viewed. |
| `hangar def <id\|búsqueda> <archivo:línea:columna>` | Prints where the name at that place is defined, from the language server. Counted from 1. |
| `hangar send <id\|búsqueda> --file <archivo> [texto...]` | Sends a file or an image to a session, with a message. |
| `hangar shot [png] --view diff\|branch\|chat\|files --session <id\|búsqueda>` | Puts that view of the session on screen, then photographs the window. |
| `hangar link --session <id\|búsqueda> <url\|clave>...` | Attaches links to another session. |
| `hangar link <url\|clave>...` | Attaches pull requests, Jira or Linear tickets (the URL or a key such as `FS-519`) or Claude artifacts to your own session, so `Ctrl+K` finds it by them. See below. |

A search matches when every word appears in the session's id, name, project, branch or
folder, ignoring case. When it matches more than one session the command lists them and asks
for the id; use the id when you have it.

### Starting a session

```bash
# A new worktree of a project Hangar knows, on a new or existing branch
hangar new --project hangar --branch kev-130-login --prompt "/ship KEV-130"

# An existing folder
hangar new --dir ~/code/runway --name "revisar deploy"

# A free chat, outside any project, in your account's chats folder
hangar new --chat "limpiar disco"

# An empty terminal, or another agent, in a folder
hangar new --dir ~/code/runway --terminal
hangar new --dir ~/code/runway --agent codex
```

`--agent` takes `claude`, `codex`, `gemini` or `opencode`. An empty terminal takes no
`--prompt` and wakes as a plain shell; only Claude Code gets its conversation resumed.

Options for all three:

- `--prompt "<texto>"` is typed into the new session once Claude Code in it is ready. The
  session starts with its account already chosen, so the `claude` wrapper never asks its
  `Account?` question. A new chat or worktree folder makes Claude Code ask whether to trust it;
  Hangar picks "Yes, I trust this folder" (down arrow, then Enter, since that dialog ignores
  digits). The prompt is typed only once Claude Code's input box is on screen, or its hooks
  reported a state with no question or dialog in the way, and has stayed so for 1.5 seconds.
  There is no timer that types it anyway: a session that is not ready after 3 minutes gets
  nothing, and the window logs that it gave up.
- `--name "<nombre>"` names the session. Without it, the session-name hook names it from the
  first prompt, ticket code first, as usual.
- `--background` opens it without changing what the user is looking at. Without it the new
  session is put on screen, which waits its turn like `show`.
- `--wait <segundos>` is how long to wait for the window (100 by default, so the command ends
  before Claude Code's Bash tool stops it at 120). A new worktree
  fetches from the remote, so it can take a while.

`--project` takes the repository's folder name (`hangar`, `runway`) or its full path. An
unknown name prints the projects you can use.

### Attaching links

A session already collects the GitHub pull requests, Jira and Linear tickets and Claude
artifacts that appear in its own Claude transcript. `hangar link` is for the ones that do not,
or to make sure one is there:

```sh
hangar link https://github.com/Example-Software-Ecosystem/web-backoffice/pull/4021
hangar link FS-519 https://linear.app/team/issue/KEV-115
```

It only attaches to the session it runs in (`HANGAR_PANE_ID`), never to another one. Anything
else, such as a plain web page, is refused with the kinds it accepts. The user then finds the
session by pasting the link, or `#4021`, `pull/4021`, `FS-519`, into `Ctrl+K`.

### Example: three tickets, three sessions

```bash
for ticket in KEV-130 KEV-131 KEV-132; do
  hangar new --project hangar --branch "$(echo "$ticket" | tr 'A-Z' 'a-z')" \
    --prompt "/ship $ticket" --background
done
hangar sessions KEV-13
```

`--background` matters here: three sessions that each took the screen would make the user watch
the window flip three times.

### Example: "llevame a la siguiente"

```bash
hangar next
```

It skips the session already on screen and your own. The order is the attention ladder the
sidebar uses: a session asking him something, then one that finished and has no answer, then
unread, stalled and sleeping ones.

## Taking turns on the screen

`show`, `next` and `new` without `--background` change what the user sees, so they wait in line:

- One agent holds the screen at a time and keeps it for at least 8 seconds, so what it showed
  stays up long enough to be read. While it holds the screen it may change it again.
- Everyone else waits in the order they asked. A command that waits longer than `--wait`
  gives up with "se acabó el tiempo esperando el turno de la pantalla".
- The user always wins. When he picks a session himself or types, every agent waits 15 more
  seconds.

Only `show`, `next`, `open`, `diff`, `filter`, `view`, `close-session` and `new` without
`--background` wait for the screen.

## Accounts stay apart

The user runs two Claude accounts for two separate organisations: personal (`~/.claude`) and work
(`~/.claude-work`). A command run from a session only sees and acts on sessions of the same
account. The others do not appear in any output, not even in a count, and naming one fails
the same way as a session that does not exist.

- **Who is asking** is found from the process tree, not from variables: the command walks its
  parent processes through `/proc/<pid>/stat` until it finds one named `claude`, and that
  process's own `CLAUDE_CONFIG_DIR`, read from `/proc/<pid>/environ`, is the caller's account
  (unset or empty is personal). Setting `CLAUDE_CONFIG_DIR` or `HANGAR_PANE_ID` on the command
  line changes nothing. A command with no `claude` above it but `CLAUDECODE=1` is treated as an
  agent too, of the account in its own `CLAUDE_CONFIG_DIR`.
- **A session's account** is the `CLAUDE_CONFIG_DIR` of the `claude` process running in it.
  When nothing runs in it, it is the account recorded when an agent opened it with
  `hangar new --chat` or `--project`, and otherwise the account `~/.claude-cli.sh` would pick
  for its folder (`byPath`, then the git remote's owner in `byOrg`, then `default`, from
  `~/.claude-accounts.json`). A sleeping session with a recorded account is woken with that
  account, whatever wakes it.
- `hangar projects` lists, and `hangar add-project`, `hangar new --project` and `--dir` accept,
  only projects and folders of your account. A free
  chat opens in your account, in its own chats folder: `~/hangar-chats` for the personal
  account and `~/hangar-chats-<profile>` for any other.
- The command filters what it lists and looks up, and the window checks again before it shows,
  reads, types into or opens anything: each request carries the caller's account, and a
  request for another account's session gets the same answer as one for a session that does
  not exist.
- A saved view that shows several projects is an agent's only when every one of them is of its
  account. `hangar views` leaves the others out, an agent cannot apply or save one, and
  `hangar view <nombre> --delete` names every project of the view, so a view that also shows
  the other account's projects is not deleted by naming its first project.
- The user, at his own terminal or a shell with no `claude` above it, sees everything.
  `hangar accounts` and `hangar phone` only exist for him: from an agent they answer like an
  unknown command.

This keeps an agent from stumbling onto the other organisation's work. It is not a security
boundary: both accounts run as the same Unix user, and the files under
`~/.local/state/hangar/control/` hold every session.

## How it works

The window and the commands talk through files in `~/.local/state/hangar/control/`:

- `sessions.json` is a snapshot of every session, rewritten by the window whenever something
  in it changes and every 5 seconds. A snapshot older than 15 seconds means the window is
  closed.
- A command that needs the window writes `requests/<id>.json` and waits for
  `replies/<id>.json`. The window reads requests on its half-second tick. A command that gives
  up removes its request, and the window drops any request past its deadline, so nothing acts
  after the command has left.

[Architecture](architecture.md) has the details.
