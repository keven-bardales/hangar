# Hangar

Hangar is a desktop app for running many coding agents side by side. Each session is a coding
agent working in its own folder or git worktree: Claude Code, Codex, OpenCode, Kimi Code,
Gemini and others, or any terminal agent you describe in the config. A sidebar lists every
session with its state (working, waiting for you, finished), project, branch and pull request,
and the main area shows the selected one.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/hangar-dark.png">
  <img alt="The Hangar window: the sidebar lists six agent sessions across four projects, each with its state, project and branch, and the main area shows one session as a conversation with its tool calls folded" src="docs/images/hangar-light.png" width="1280">
</picture>

Sessions survive closing the window. A small daemon, `hangard`, owns every terminal, so you can
close Hangar, or have it crash, and come back to the same agents still running. The window,
`hangar-next`, is drawn on the GPU with [iced](https://iced.rs), so typing and scrolling stay
fast while agents keep the CPU busy.

![A session read as a conversation, the bandeja that walks you through the sessions waiting for an answer, the Ctrl+K search over every session, a session as a terminal, and the light theme](docs/images/demo.gif)

The screenshots use made-up sample data, not a real machine: `scripts/screenshots/take.sh`
builds it and takes them.

**Status:** early. It runs on Linux and Windows. On macOS the tests pass in CI and the release
workflow builds the package, but nobody has used the app on a Mac yet. Much of the interface is still in Spanish; English
is in progress.

## What you get

- **Many agents at once.** Start a session with any agent from the "+" menu, or from a terminal
  with `hangar new --dir <folder> --agent <id>`. [docs/agents.md](docs/agents.md) lists the
  built-in agents and how to add your own.
- **Sessions that outlive the window.** `hangard` keeps the terminals; a restart of the window
  reattaches to them. After a reboot, a Claude Code or OpenCode session resumes its
  conversation when you open it; other agents start fresh.
- **Asks for your eyes.** On Windows, when a session needs you, Hangar plays its own two-note chime
  and lights its taskbar button until you bring the window forward. "No molestar"
  silences both. With several windows, each one does this only for the sessions its filter
  shows, and a click on its notification opens the session there; the first window takes
  every session no other window shows.
- **Several windows.** "Nueva ventana" in `Ctrl+K` opens another window of the same Hangar,
  with its own session filter, layout and taskbar button, for example one per project. `hangar
  show` and `hangar shot` act on the window opened last.
  "Letra de esta ventana" puts a letter or digit on a window's icon and title ("Hangar P");
  a window with a letter opens again with Hangar, and on Windows pinning its taskbar button
  reopens that same window with its filter.
- **State at a glance.** With Claude Code's hooks installed, each session reports whether it
  is working, needs you or finished; other agents' state is guessed from screen activity.
  `Ctrl+Shift+A` jumps to the session that most recently asked for you.
- **A chat view.** Claude Code sessions can be read as a conversation, with tool calls folded
  to one line, instead of a terminal (`Ctrl+2` for chat, `Ctrl+1` for the terminal). Other
  agents show their terminal. What you leave unsent in a conversation's box (words, attached
  files and pictures, long pasted text) is kept in `state/hangar-next/chat-draft` and comes
  back after closing Hangar, a crash or in another window, until you send or clear it.
- **The code beside the agent.** A file tree, an editor, uncommitted changes and the branch's
  diff for the session's worktree.
- **Agents that drive Hangar.** The `hangar` command lets an agent list, read, start, rename and
  close sessions, and report its state. See [docs/agent-control.md](docs/agent-control.md).
- **Turns read aloud.** With "Voz" on in Ajustes, the end of each agent's turn is spoken: a
  short answer as written, a long one summarized in a sentence or two that ends on the agent's
  question. It works with any agent, through the system's voices, Gemini, Vertex AI, ElevenLabs
  or a command of your own; `hangar voice on|off [session]` switches it. "Conversar por voz" in
  a card's menu goes further: you speak, the agent answers one short step at a time out loud,
  and the microphone opens again for your next turn. See [docs/voice.md](docs/voice.md).
- **Settings three ways.** `Ctrl+,` opens the settings screen: theme, font, agents and their
  accounts, where worktrees go, the default view. `hangar config list|get|set|edit` changes the
  same keys from a terminal, and a hand edit of `config.json` is picked up at once; a broken
  file is reported with its line and the last good settings stay. See
  [docs/config.md](docs/config.md).
- **Your sessions on your phone.** Hangar serves a phone app (built with Expo, installed from the
  browser) that lists the sessions, reads and answers each conversation, shows which subagents
  are working and since when, stops or steers an agent, takes dictation and shows its terminal
  and its code. It can notify you with the app closed and ask for Face ID. "Conectar teléfono" in `Ctrl+K`, or `hangar phone pair`, shows a QR code: scan it and
  the phone is paired with a key of its own that you can revoke. It reaches your computer
  through [Tailscale](https://tailscale.com), never the open internet. See
  [docs/phone.md](docs/phone.md).
- **What the agents are running.** The runs view and `hangar runs` show the heavy commands
  (tests, builds, installs) the agents send through a one-at-a-time queue: since when, their
  memory and which session started each. Today that queue is a Claude Code hook you set up
  yourself; a queue built into Hangar is planned. See [docs/runs.md](docs/runs.md).

[docs/features.md](docs/features.md) is the full reference: every view, the shortcuts and the
files Hangar writes.

## Install

You need `git` and at least one coding agent that already runs in your terminal, signed in
with your own account or subscription.

**Linux (x86_64) and macOS (Apple Silicon):**

```sh
curl -fsSL https://raw.githubusercontent.com/keven-bardales/hangar/main/install.sh | sh
```

**Windows 10 or 11, in PowerShell:**

```powershell
irm https://raw.githubusercontent.com/keven-bardales/hangar/main/install.ps1 | iex
```

Both download the latest [release](https://github.com/keven-bardales/hangar/releases), check
its SHA-256 against the release's `SHA256SUMS`, and run the installer inside the package. They
install for your user only, with no administrator rights. On Windows the programs go to
`%LOCALAPPDATA%\Programs\Hangar`; on Linux to `~/.local/lib/hangar`; on macOS `Hangar.app` goes
to `/Applications`. Each also starts `hangard` at login and adds Claude Code's hooks to
`~/.claude/settings.json`, keeping a copy of the old file.

To install a package by hand, use the .deb, or uninstall, see
[docs/install.md](docs/install.md).

Known gaps:

- **Unsigned programs.** Windows SmartScreen and macOS Gatekeeper warn on first launch;
  [docs/install.md](docs/install.md) says how to get past each.
- **Architectures.** x86_64 only on Windows and Linux, Apple Silicon only on macOS.
- **macOS.** Untested on real hardware. Notifications, opening links, pasting images and
  dictation call Linux tools and do not work there yet.

## Quick start

1. Open Hangar from the Start menu, the applications menu or Launchpad.
2. Press `Ctrl+Shift+N`, pick a project ("+ agregar proyecto" adds a repository) and Hangar
   creates a git worktree and starts Claude Code in it. After a project's first worktree,
   Hangar keeps a spare checkout of it in `.hangar-spares` inside the worktrees folder, so the
   next one opens in about a second. Claude Code does not ask whether to trust a worktree or a
   free chat Hangar made: Hangar marks that folder trusted in Claude Code's config
   (`~/.claude.json`, or `.claude.json` in another account's config folder) before starting it.
   `Ctrl+Shift+T` opens a session in an
   existing worktree instead, and the "+" menu of the tab strip starts another agent.
3. Open more sessions the same way. `Ctrl+Shift+Up` and `Ctrl+Shift+Down` move between them;
   `Ctrl+K` searches sessions, views and commands.
4. Close the window whenever you like. The agents keep working, and reopening Hangar shows them
   where they were.

If you installed without hooks, run `hangar hooks install` once so Claude Code sessions report
their real state. [docs/hooks.md](docs/hooks.md) explains what the hooks do.

## Build from source

Hangar is a Rust workspace (edition 2024). Install Rust with [rustup](https://rustup.rs).

**Linux:** the libraries the window draws with and the artifact viewer's webview. On Debian or
Ubuntu:

```sh
sudo apt install build-essential pkg-config libwebkit2gtk-4.1-dev libgtk-3-dev \
  libxkbcommon-dev libwayland-dev libx11-dev libxcursor-dev libxrandr-dev libxi-dev \
  libvulkan-dev libfontconfig1-dev
```

[docs/linux.md](docs/linux.md) lists the optional tools for clipboard images, notifications and
the file picker.

**Windows:** the [MSYS2](https://www.msys2.org) UCRT64 toolchain, which the release is built
with: `pacman -S mingw-w64-ucrt-x86_64-rust mingw-w64-ucrt-x86_64-gcc
mingw-w64-ucrt-x86_64-pkgconf`. [docs/windows.md](docs/windows.md) has the details.

**macOS:** the Xcode Command Line Tools (`xcode-select --install`).

Then build and run:

```sh
cargo build --release --workspace
./target/release/hangard &
./target/release/hangar-next
```

A bare `cargo build` covers only the daemon, the `hangar` command and their libraries; the
window needs `--workspace` or `-p hangar-next`. To try a build without touching an installed
Hangar's sessions, give both programs a scratch profile:

```sh
./target/release/hangard --profile /tmp/hangar-trial &
./target/release/hangar-next --profile /tmp/hangar-trial
```

To pack the same installers the releases ship: `packaging/linux/package.sh`,
`packaging/macos/build-app.sh` or `packaging/windows/bundle.sh`.

To take the README pictures again after a visual change, build the release binaries and run
`scripts/screenshots/take.sh`, which needs git, Python 3 and ffmpeg. It writes
`docs/images/`, including `social-preview.png`, the 1280x640 picture GitHub shows when the
repository is linked; git cannot set that one, so upload it by hand under the repository's
Settings, General, Social preview.

## Documentation

- [Features](docs/features.md): every view, the shortcuts and the files Hangar writes.
- [Install](docs/install.md): packages, upgrades, uninstalling and known gaps per system.
- [Coding agents](docs/agents.md): the built-in agents and how to add one.
- [Agent control](docs/agent-control.md): the `hangar` commands agents use.
- [Settings](docs/config.md): every setting and the three ways to change it.
- [Phone](docs/phone.md): pairing a phone and what the phone app does; its code is in
  [apps/mobile](apps/mobile/README.md).
- [Runs](docs/runs.md): the heavy commands agents run.
- [Hooks](docs/hooks.md): how an agent reports its real state.
- [The daemon](docs/daemon.md): how `hangard` keeps sessions alive.
- [Architecture](docs/architecture.md): how the code is organized.
- [Decisions](docs/decisions.md) and [roadmap](docs/roadmap.md).

## Contributing

Issues and pull requests are welcome. [CONTRIBUTING.md](CONTRIBUTING.md) covers building,
testing and the pull request flow, and [AGENTS.md](AGENTS.md) the code conventions. Report
security problems privately, as [SECURITY.md](SECURITY.md) describes.

## License

Hangar is licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option. Unless you explicitly state otherwise, any contribution you intentionally submit
for inclusion in Hangar, as defined in the Apache-2.0 license, is dual licensed as above,
without any additional terms or conditions.
