# Settings

Everything Hangar lets you change lives in one file, `config.json`, in the config folder of
your profile (`hangar config path` prints it). You can change it three ways, and all three
follow the same rules, so a value one of them refuses is refused by the others too:

- **The window:** "Ajustes", opened with `Ctrl+,`, from the command palette or from the
  sliders icon at the bottom of the activity bar.
- **The terminal:** `hangar config`, described below.
- **The file:** open `config.json` in any editor. Hangar notices the change within about a
  second and uses it.

The daemon, `hangard`, owns the file. When it runs, the window and `hangar config` send
changes to it, and it saves the file and tells every open window. When it does not run,
`hangar config` writes the file itself. Either way the file is replaced in one step and only
your user can read it.

## The settings

"When it shows" says when a change takes effect: at once, in the sessions you open after the
change, or the next time Hangar starts.

| Key | In `config.json` | Default | When it shows | What it takes |
| --- | --- | --- | --- | --- |
| `appearance.theme` | `theme` | `dark` | at once | `dark` or `light` |
| `appearance.font` | `font` | `JetBrains Mono` | at once | the terminal font's family |
| `appearance.font_size` | `font` | `11` | at once | points, 6 to 72, in halves |
| `agents.command` | `command` | `claude` | new sessions | the command that starts Claude Code |
| `agents.default` | `default_agent` | `claude` | new sessions | the id of a known agent |
| `workspaces.dir` | `workspaces_dir` | `~/orca/workspaces` | new sessions | a folder |
| `workspaces.chats_dir` | `chats_dir` | `~/hangar-chats` | new sessions | a folder |
| `workspaces.repos` | `repos` | the repositories found at first start | at once | read only here |
| `behavior.default_view` | `chat.default_view` | `chat` | at once | `chat` or `terminal` |
| `behavior.chat_density` | `chat.density` | `cómoda` | at once | `cómoda` or `compacta` |
| `behavior.hide_rails` | `chat.hide_rails` | `false` | at once | `true` or `false` |
| `behavior.browser_view` | `browser_view` | `false` | new sessions | `true` or `false` |
| `terminal.allow_clipboard_write` | `terminal.allow_clipboard_write` | `false` | restart | `true` or `false` |
| `voice.binary` | `voice.binary` | none | restart | the dictation program, or empty |
| `voice.model` | `voice.model` | none | restart | the dictation model file, or empty |
| `voice.language` | `voice.language` | `es` | restart | a language code |
| `speech.enabled` | `speech.enabled` | `false` | at once | `true` or `false`: read each finished turn aloud |
| `speech.provider` | `speech.provider` | `system` | at once | `system`, `gemini`, `vertex`, `elevenlabs` or `command` |
| `speech.voice` | `speech.voice` | the provider's | at once | the voice's name or id, or empty |
| `speech.model` | `speech.model` | the provider's | at once | the speech model, or empty |
| `speech.command` | `speech.command` | none | at once | the program the `command` provider runs |
| `speech.language` | `speech.language` | read from the answer | at once | a language code that wins, or empty |
| `speech.summarizer` | `speech.summarizer` | `none` | at once | `none`, `gemini`, `vertex` or `command` |
| `speech.summarizer_model` | `speech.summarizer_model` | `gemini-flash-latest` | at once | the text model that summarizes |
| `speech.summarizer_command` | `speech.summarizer_command` | none | at once | the program the `command` summarizer runs |
| `speech.listen` | `speech.listen` | `system` | at once | `system`, `gemini`, `vertex`, `elevenlabs` or `command`: who transcribes a spoken conversation |
| `speech.listen_model` | `speech.listen_model` | the provider's | at once | the model that transcribes |
| `speech.listen_command` | `speech.listen_command` | none | at once | the program the `command` listener runs |
| `speech.vertex_project` | `speech.vertex_project` | `gcloud`'s project | at once | a Google Cloud project id |
| `speech.vertex_location` | `speech.vertex_location` | `global` | at once | a Vertex AI region |
| `ticket_links.<PREFIX>` | `ticket_links` | none | at once | a URL with `{key}` where the ticket key goes |

`appearance.font` and `appearance.font_size` are the two halves of `font`, which holds a
description such as `"JetBrains Mono 11"`. `agents.command` is how you run Claude Code
through a wrapper of your own; `agents.default` set to `claude` keeps using it.

Repositories are added and removed with "Agregar repositorio…" in the window or with
`hangar add-project` and `hangar remove-project`, because each one also carries its icon and
logo. Agents are listed, added and removed with `hangar config agents`, described in
[agents.md](agents.md).

`speech.muted` lists the sessions read in silence one by one; it changes from a card's menu
or with `hangar voice off <session>`. API keys are never in this file: see
[voice.md](voice.md).

Keys Hangar does not know, at the top level of the file, are kept as they are when Hangar
saves it. The open sessions, snoozes, "No molestar" and the paired phone are kept by the
daemon and are not settings.

## From the terminal

```text
hangar config path                 the file's location
hangar config list [--json]        every key, its value, its default, when it shows
hangar config get <key> [--json]   one value
hangar config set <key> <value>    checks the value, then saves it
hangar config unset <key>          back to the default
hangar config edit                 opens the file in your editor
hangar config agents list
hangar config agents add <id> <command...> [--name <name>]
hangar config agents remove <id>
```

For example, `hangar config set appearance.theme light` changes the theme of every open
window at once, and `hangar config set behavior.default_view terminal` makes sessions open
in their terminal.

`hangar config edit` opens a copy of the file in `$VISUAL`, else `$EDITOR`, else the
system's text editor (Notepad on Windows, TextEdit on macOS, `nano` or `vi` elsewhere). When
the editor closes it checks the copy. A copy that reads is saved; one that does not is
refused with the line and the key that are wrong, the file stays as it was, and in a
terminal it offers to open the copy again.

## Editing the file by hand

Hangar checks a hand edit the same way. When the file reads, every window shows the change.
When it does not, for example after a missing comma, Hangar keeps running on the last
settings that read, leaves your text alone so you can fix it, and every window shows the
problem with its line, column and key in the status bar and at the top of "Ajustes".

When Hangar starts and `config.json` does not read at all, it starts with the default
settings and the window says so. If it can, it first moves the broken file aside and names
where it went.
