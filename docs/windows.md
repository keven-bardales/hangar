# Hangar on Windows

Hangar runs on Windows 10 1809 or later, 64 bit: `hangard`, the daemon that owns every terminal,
`hangar-next`, the window, and the `hangar` command.

## Install

[install.md](install.md) says how to install Hangar from a release.

## Build from source

`packaging/windows/bundle.sh` builds `target/Hangar-windows-<version>-<commit>.zip` with the
session daemon, the window and the `hangar` command. Whoever gets it unpacks it and double clicks
`Instalar.cmd`; `LEEME.txt` inside tells them, in Spanish, what to install first (Git for Windows
and Claude Code). The installer needs no administrator rights:

- copies the programs to `%LOCALAPPDATA%\Programs\Hangar`, stopping a previous install first;
- adds `bin\cli` and `bin` to the user's `PATH`;
- runs `hangar hooks install`, which merges the hooks of [hooks.md](hooks.md) into Claude
  Code's `settings.json` and keeps the old file as `settings.json.bak-hangar-<ms>`;
- adds Hangar to the Start menu and hangard to Startup, and starts both.

`Desinstalar.cmd` undoes all of it and keeps `~\.config\hangar` and `~\.local\state\hangar`.
`install.ps1 -Prefix <folder> -Settings <file> -FilesOnly`, and the same options of
`uninstall.ps1`, try both without touching the `PATH`, the shortcuts or the real settings.

`hangardw.exe` starts the daemon with its console hidden; `hangar-next.exe` is a window program
in a release build. `bin\cli\hangar.exe` is the command line and prints in any terminal.

## What is different

- **Shell:** Git Bash, from `CLAUDE_CODE_GIT_BASH_PATH`, then the usual folders, then `PATH`.
  Without it, Windows PowerShell. WSL's `bash.exe` is never used. The start script of each session
  is in `~/.local/state/hangar/start`.
- **Folders:** `~/.config/hangar` and `~/.local/state/hangar` under your home, as on Linux.
- **Accounts:** `~/.claude-cli.sh` picks the account when it is installed and the shell is Git Bash.
  Otherwise Hangar sets the account that `~/.claude-accounts.json` gives the folder, so a session
  never takes the account Hangar itself was started with. A
  `claude` typed later in the shell left behind keeps that account.
- **Closing a session** ends its whole process tree with `taskkill /T`.
- **Stay awake:** it prevents sleep from inactivity. Closing the lid follows Windows' power options.
- **Dictation:** records through Windows' MCI. Set `voice.binary` and `voice.model` in the config.
- **gh accounts:** the main one in `%AppData%\GitHub CLI`, extra ones in `~/.config/gh-<name>`.

## Known limits

- An agent is recognised by a process named `claude.exe`. Claude Code installed with npm runs as
  `node.exe`: the account falls back to the environment, so use the native installer.
