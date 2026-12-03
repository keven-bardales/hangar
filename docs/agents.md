# Coding agents

Hangar runs any coding agent that works in a terminal. Each agent is described by a profile:
how to start it, how to resume and fork its conversations, how to tell from its screen that it
is ready for a first message, and what it can do. The profiles live in
`crates/hangar-core/src/agent.rs`, and `config.json` can change them or add new ones without
a new build.

A session's record in `config.json` names its agent in `agent` (and, for older programs that
read it, in `run`). A session without one runs the configured `command`, which is Claude Code.

## Built-in agents

| `id`           | Name        | Program        | Resume and fork                                       |
| -------------- | ----------- | -------------- | ----------------------------------------------------- |
| `claude`       | Claude Code | `claude`       | `--resume`, `--continue`, `--session-id`, `--fork-session` |
| `codex`        | Codex       | `codex`        | starts plainly; first message as `codex '<text>'`     |
| `gemini`       | Gemini      | `gemini`       | starts plainly; first message as `gemini -i '<text>'` |
| `opencode`     | OpenCode    | `opencode`     | `--session <id>`, `--continue`, `--fork`, `--prompt`  |
| `qwen`         | Qwen Code   | `qwen`         | starts plainly                                        |
| `kimi`         | Kimi Code   | `kimi`         | starts plainly                                        |
| `aider`        | Aider       | `aider`        | starts plainly                                        |
| `cursor-agent` | Cursor      | `cursor-agent` | starts plainly                                        |
| `copilot`      | Copilot     | `copilot`      | starts plainly                                        |
| `goose`        | Goose       | `goose`        | starts plainly                                        |
| `amp`          | Amp         | `amp`          | starts plainly                                        |

Only flags read from an agent's own `--help` are filled in: Claude Code's are the ones Hangar
always used, and OpenCode's come from `opencode --help` (version 1.19). Codex's and Gemini's
first-message forms are their documented ones and were not checked against an installed copy.
Every other agent
starts plainly, never resumes, and cannot be forked until someone checks its flags and adds
them, either in `agent.rs` or in `config.json` as below.

The "+" menu of a tab strip always offers Claude Code, Codex, Gemini and OpenCode, and adds any
other built-in agent whose program is in `PATH`. `hangar new --dir <folder> --agent <id>` opens
a session running any agent of the registry, including the ones `config.json` adds.

## What a profile holds

| Field           | What it is                                                                     |
| --------------- | ------------------------------------------------------------------------------ |
| `id`            | The name `--agent` and a session's record use. Letters, digits, `-` and `_`.   |
| `name`, `glyph` | What the cards and the menu show.                                              |
| `program`       | The command that starts it, arguments allowed (`"my-agent --fast"`).           |
| `process_names` | The names its processes have, without `.exe`. Defaults to the program's first word. |
| `launch`        | The command templates below.                                                   |
| `account`       | `{ "env", "default_dir" }`: the variable that picks its config folder, for accounts. |
| `screen`        | `"claude"` reads Claude Code's input box; `"generic"` waits for a quiet screen. |
| `ids`           | `"uuid"` or `"token"`: the shape its conversation ids have.                    |
| `capabilities`  | `fork`, `rewind`, `voice`, `statusline`, `slash`, `artifacts`, `image_paste`.  |

### Launch templates

Each template is a command line in which `{program}` stands for the profile's program and
`{id}` for a conversation id. A template that is missing or empty means the agent cannot do
that, and Hangar falls back to a plain start.

| Template        | When Hangar runs it                                                 | Claude Code                                  |
| --------------- | ------------------------------------------------------------------- | -------------------------------------------- |
| `fresh`         | A plain start, and the last fallback of every other command.        | `{program}`                                  |
| `fresh_with_id` | A new session, under an id Hangar chose so the chat follows it.    | `{program} --session-id {id}`                |
| `resume_id`     | A sleeping session that reported its conversation id wakes.         | `{program} --resume {id}`                    |
| `resume_last`   | The first sleeping session of a folder, with no id, wakes.          | `{program} --continue`                       |
| `fork`          | "Bifurcar": a copy of conversation `{id}` that goes on on its own.  | `{program} --resume {id} --fork-session`     |
| `fork_with_id`  | The same copy under the id `{new}` Hangar chose.                    | `... --fork-session --session-id {new}`      |
| `prompt`        | A new session that starts with the message `{prompt}`.              | none: Claude Code's message is typed         |

Commands are joined with `||` so a refused id still leaves the agent running, for example
`opencode --session 'ses_1' || opencode --continue || opencode`. On Windows PowerShell the same
chain is translated as every other command is.

A conversation id goes on the command line only when it is letters, digits, `.`, `_` and `-`
(at most 128), starting with a letter or digit so it is never read as a flag. With `"token"`
it is also single-quoted; Claude Code's `"uuid"` ids go as they are, so its commands stay the
ones Hangar always ran. Anything else is dropped as if no id had been reported.

## Adding or changing an agent in `config.json`

`"agents"` is an array. An entry whose `id` is a built-in agent changes only the fields it
names; any other `id` adds an agent, which starts plainly unless it gives templates.

```json
{
  "agents": [
    { "id": "codex", "launch": { "resume_last": "{program} resume --last" } },
    { "id": "opencode", "launch": { "fork": "" } },
    {
      "id": "my-agent",
      "name": "My agent",
      "glyph": "★",
      "program": "my-agent --fast",
      "launch": { "resume_last": "{program} --continue" }
    }
  ]
}
```

The first entry teaches Hangar to resume Codex's latest conversation, the second turns
OpenCode's fork off, and the third adds an agent `hangar new --agent my-agent` can open. An
entry whose `id` is `shell` or holds other characters is ignored. An entry Hangar cannot read,
such as a template that is not text, is skipped with a warning on the daemon's output; the
other entries and the rest of `config.json` still load.

The same entries can be written without opening the file. `hangar config agents add my-agent
my-agent --fast --name "My agent"` adds the third one, `hangar config agents remove my-agent`
removes it (for a built-in agent, it removes your changes), and `hangar config agents list`
shows every agent with where it comes from and whether its program is installed. The "Agentes"
section of "Ajustes" in the window does the same. `agents.default` (`hangar config set
agents.default codex`) picks the agent a new session runs when none is named; see
[config.md](config.md).

## A session's first message

Hangar reads only Claude Code's screen. `hangar new --prompt` and `hangar send` to a Claude Code
session that is still starting wait for its input box, past the folder trust dialog and the
account question, then type the message, as before.

Hangar never types into another agent's screen on a guess, because on a folder trust dialog
the Enter that ends the message would grant trust. Instead:

- `hangar new --agent <id> --prompt <text>` puts the message on the command line through the
  agent's `prompt` template, quoted for the shell the session starts in: single quotes in bash,
  and in PowerShell single quotes with `'` and typographic quotes doubled.
- Some messages are not sent, because they could not reach the agent as one plain argument:
  one that starts with `-` (after spaces), which the agent would read as an option; one with a
  control character other than a newline or tab; and, when sessions start in PowerShell, one
  with `||`, a double quote or a closing backslash, which Windows PowerShell 5.1 splits into
  several arguments.
- When the message is not sent, because the agent has no `prompt` template or for one of those
  reasons, the agent starts plainly and `hangar new` fails with a message naming the session
  and the reason.
- `hangar send` to such an agent while it starts, sleeps or shows a trust dialog types nothing
  and says so; a sleeping session is woken. Once it runs, `hangar send` types as it always did.

A card still shows another agent as ready once its screen drew something and then stayed still
for a few seconds (`control::QUIET_READY_MS`), but never while it shows Codex's or Gemini's
trust dialog ("Do you trust the contents of this directory?", "Do you trust this folder?").
Nothing is pressed on such an agent's dialogs.

## Not yet per agent

Transcripts (the chat view), hooks that report state, account switching and the window's
capability checks still assume Claude Code. Another agent's session shows as a terminal, its
state is guessed from screen activity, and it runs with the folder's account.
