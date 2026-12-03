# Reporting a session's real state

Hangar shows four states per session: **trabajando** (working), **te necesita** (needs you),
**listo** (done) and **en pausa** (paused). Pausing is a button; the other three come from the
agent, and this page is how the agent reports them.

## Why hooks are needed

Without them, Hangar guesses. It watches the terminal screen and calls a session "working" while
it keeps redrawing, because Claude Code animates a spinner while it thinks. That guess cannot
tell apart the two states that matter most: a session **waiting for your answer** and a session
that **finished its turn** both sit there with a still screen. The only signal left is the
terminal bell, and not every question rings it.

Claude Code fires a hook at each of those moments, so the agent can say which one it is. With the
hooks installed, the states are reported, not inferred. Without them, Hangar keeps guessing, so
nothing breaks if you skip this.

## The command

Inside a Hangar session, the environment variable `HANGAR_PANE_ID` identifies the pane, and:

```bash
hangar status working     # the agent started working
hangar status needs-you   # the agent is waiting for you
hangar status done        # the agent finished its turn
```

writes one word to `~/.local/state/hangar/status/$HANGAR_PANE_ID`, which the app reads twice a
second. Outside a Hangar session the variable is unset and the command exits with an error,
which is why the hooks below end in `|| true`: a Claude Code session in an ordinary terminal must
not fail because of them.

`hangar status paused` is refused on purpose. Pausing is your decision, not the agent's.

## The hooks

`hangar` has to be on `PATH` for this to work. Either install it:

```bash
ln -sf ~/code/hangar/target/release/hangar ~/.local/bin/hangar
```

or write the full path in the commands below. On Windows, `install.ps1` does it; see
[windows.md](windows.md). The commands run in Git Bash as they are.

`hangar hooks install` adds them for you, merged into what the file already has, and
`hangar hooks remove` takes them out; both keep the old file beside it as
`settings.json.bak-hangar-<time>`, with the same permissions as `settings.json` since it may
hold API keys, and delete all but the newest 3 of those copies. The new file is written beside
the old one and renamed over it, so Claude Code never reads it half written. By hand, add these to
the `hooks` block of `~/.claude/settings.json`. The file already has a `hooks`
block, so merge these entries into it rather than replacing it. The user runs two Claude accounts
through `~/.claude-cli.sh`, which switches `CLAUDE_CONFIG_DIR` between `~/.claude` and
`~/.claude-work`; each directory has its own `settings.json`, so **both** need the entries:

```json
{
  "hooks": {
    "SessionStart": [
      {
        "hooks": [{ "type": "command", "command": "hangar status done || true" }]
      }
    ],
    "UserPromptSubmit": [
      {
        "hooks": [{ "type": "command", "command": "hangar status working || true" }]
      }
    ],
    "PreToolUse": [
      {
        "hooks": [{ "type": "command", "command": "hangar status working || true" }]
      }
    ],
    "Notification": [
      {
        "matcher": "permission_prompt|elicitation_dialog|elicitation_url_dialog|agent_needs_input",
        "hooks": [{ "type": "command", "command": "hangar status needs-you || true" }]
      }
    ],
    "Stop": [
      {
        "hooks": [{ "type": "command", "command": "hangar status done || true" }]
      }
    ]
  }
}
```

And one more on `UserPromptSubmit`, which names the session and records which conversation
runs in it:

```json
{ "type": "command", "command": "'/full/path/to/hangar-session-name' || true" }
```

Every package installs that script beside `hangar` (in `Hangar.app/Contents/Resources` on
macOS), and `hangar hooks install` writes its full path, single-quoted for the shell, replacing
an older entry that ran it by bare name. A bare `hangar-session-name` would run whatever
program by that name comes first on `PATH`, on every prompt. When the script is not installed
beside `hangar`, as in a build folder, no session-name hook is added and an entry you wrote by
hand stays.

On macOS the hook first checks for a real `python3`. Without the Command Line Tools,
`/usr/bin/python3` is a stub that opens Apple's install dialog every time it runs, so the hook
runs the script only when `python3` is another program or `xcode-select -p` finds the tools.
`hangar hooks install` says so when this Mac has no real `python3`; `xcode-select --install`
adds it, and the hook already installed starts naming sessions.

What each one means:

- **PreToolUse** fires before every tool call, the ones of agents running in the background
  included, and reports *trabajando*. It keeps the card working while background agents run
  after the main turn ended, and when Claude Code picks up again on its own because one of
  them finished, which sends no prompt. Hangar also treats a *done* report as working while
  the screen says "Waiting for N background agent".

- **SessionStart** fires when a session opens or is resumed, and reports *listo*: a session
  that just came back has nothing pending. Without it a restored pane has no reported state
  until the first prompt, and falls back to guessing from screen activity.
  It is also the signal `hangar new --prompt` waits for before typing the first prompt into a
  session an agent opened; see [agent control](agent-control.md).
- **UserPromptSubmit** fires when you send a prompt, so the session goes to *trabajando*.
- **Notification** fires when Claude Code needs you: a permission prompt or a question it asks.
  The session goes to *te necesita*. The matcher leaves out `idle_prompt`, the notification
  Claude Code also sends a minute after a finished turn: without it, every session that
  finished and said it needs nothing turned yellow. A finished session whose reply asks you
  for something still goes to the top of "solo lo que te espera", from its footer.
- **Stop** fires when the agent finishes its turn. The session goes to *listo*.

## Naming a session from its first prompt

The name comes from the conversation's first prompt, read from its transcript, so a session
that lost its name halfway is not named after whatever was typed last.

`scripts/hangar-session-name` reads the prompt out of the hook payload and calls
`hangar rename`. It runs the `hangar` installed beside it, else the first one in a folder of
`PATH` written as a full path. It never runs one from the project folder the agent works in:
Windows looks there before `PATH`, so a `hangar.exe` committed to a repository would otherwise
run on every prompt. With a ticket key such as `FS-107` or a `#45` in the prompt, the name is the
code plus the first meaningful words of the prompt, such as `FS-107 · login falla ventas`, and
the agent is asked to replace those words with the ticket's real title. Without a code, the name
is the first few meaningful words.

It names a session **once**. Before doing anything it checks the saved name in
`~/.config/hangar/config.json`, or in `<profile>/config/config.json` for a session of
`hangard --profile <profile>` (`HANGAR_PROFILE`), so it never overwrites the name you typed with `Ctrl+Shift+R`
or the one the agent set because you asked it to. A saved name that is only a code, such as
`FS-107`, counts as unnamed and gets upgraded on the next prompt.

The ticket code is the session's id, so it is never dropped. The script remembers it in
`~/.local/state/hangar/session-code/<pane-id>`, and when a later rename leaves it out, from the
agent or from `Ctrl+Shift+R`, the next prompt puts it back in front: `FS-107 · <name>`. On the prompt where it does name a session it
prints one line of context telling the agent it may improve on that name with
`hangar rename "<name>"`, which is how "rename this session" works from inside the agent.

Outside a Hangar pane `HANGAR_PANE_ID` is unset and the script exits quietly, so the same
settings file works in an ordinary terminal.

## Resuming the same conversation

The hook payload carries Claude Code's `session_id`, and the script passes it to
`hangar session-id`, which writes `~/.local/state/hangar/claude-session/<pane-id>`. Hangar
saves it with the session, so reopening the app runs `claude --resume <id>` per pane and each
one comes back to its own conversation.

This is recorded on every prompt, not only the first, because `/clear` starts a new
conversation in the same pane. A pane that never reported an id falls back to
`claude --continue`, and a stale id falls back too, since the command is
`claude --resume <id> || claude --continue`.

The id goes on a command line, so it must look like one: `hangar session-id`, the daemon and
the command that resumes the session accept only letters, digits, `.`, `_` and `-`, starting
with a letter or digit. Anything else is dropped as if no id had been reported.

## Closing a session when the work is done

An agent ends its own session with `hangar close`, and its session and worktree with
`hangar close --worktree`. Both act at once; Hangar opens no window. Run them when the user asked
for it, or when the session has nothing left to do and nothing pending.

| Command | What happens |
| ------- | ------------ |
| `hangar close` | Closes this session. The worktree stays. |
| `hangar close --worktree` | Closes every session in this worktree, deletes the worktree, and deletes its branch when git says it is merged or pushed. |
| `hangar close --worktree --force` | The same, skipping the pending-work check. Only when the user said to discard the work. |

`--worktree` refuses, exits 1 and closes nothing when the worktree has uncommitted or untracked
files, or commits missing from its upstream, or, with no upstream, commits missing from the
default branch. The reason goes to stderr, so the agent can tell the user what is left. It also
refuses the main checkout of a repository and a locked worktree, even with `--force`, and a
worktree with submodules unless `--force`, because git would refuse to remove those after the
answer was sent.

The command waits up to 30 seconds for the window's answer. When the window is not running it
says so, exits 1 and closes nothing. A success closes the pane the command runs in, so the agent
may never see its own exit code. The Claude conversation transcript under `~/.claude*/projects`
is never deleted: `hangar chat` lists it and `claude --resume <id>` reopens it.

## Checking it works

In a Hangar session, run `hangar status needs-you` by hand. The row's dot turns into a yellow
`◆`, and the attention row at the top of the sidebar names that session within half a second.
Then run `hangar status done` and it goes grey.

If nothing changes, check that `HANGAR_PANE_ID` is set (`echo $HANGAR_PANE_ID`) and that
`~/.local/state/hangar/status/` holds a file named after it.
