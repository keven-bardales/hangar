# hangard

The Hangar session daemon. It owns every terminal and session, so a Hangar window can close,
crash or be replaced while every agent keeps running. Clients talk to it over a local socket;
the protocol is documented in `crates/hangar-proto/src/lib.rs`, and the design in
`docs/daemon.md`.

## Commands

| Command                           | What it does                                                |
| --------------------------------- | ----------------------------------------------------------- |
| `hangard`                         | Serve the real config and state folders.                    |
| `hangard --profile <dir>`         | Serve `<dir>/config` and `<dir>/state` instead.             |
| `hangard import --profile <dir>`  | Copy the real `config.json` into `<dir>/config`.            |
| `hangard stop [--profile <dir>]`  | Stop the daemon; refused while any session is awake.        |
| `hangard stop --force`            | Stop it anyway, ending every running program.               |

## Starting without a console window on Windows

`hangard.exe` is a console program, so `hangard stop` and `hangard import` print in a terminal
and the terminal waits for their exit code. Started at sign-in, it would open a console
window. `hangardw.exe` avoids that: it starts `hangard.exe`, next to it, with
`CREATE_NO_WINDOW`, passes its arguments through, writes what the daemon prints to
`<state>/hangard.log` (on Windows `~\.local\state\hangar\hangard.log`; the previous start's log moves to `hangard.log.1`)
and exits. The Startup shortcut the installer adds points at `hangardw.exe`; see
[docs/install.md](../../docs/install.md).

We chose a launcher over building `hangard` as a Windows GUI program that attaches to its
parent's console. A GUI program gets no console of its own, so every console program the
daemon starts outside a pseudo console (`git`, for one) would open a window, and terminals do
not wait for a GUI program, so `hangard stop` would return before it finished and lose its
exit code.

## The `hangar` command its sessions run

Agents drive Hangar with `hangar sessions`, `hangar new` and the other commands of
`hangar --help`. On Windows nothing links `hangar` into a folder of `PATH`, so an older
`hangar.exe` found first, from an earlier install, would answer instead, and read the daemon's
files in a format it no longer knows. The Windows build therefore ships `hangar-cli.exe`, the
same commands, as `bin\cli\hangar.exe`. When that file is there, every
session the daemon starts gets `bin\cli` first in its `PATH`. The folder holds only that
program, so no library beside it can hide another program's.

## One daemon per state folder

On start the daemon takes an exclusive lock on `<state>/hangard.lock`, then binds its socket,
and only then reads and saves `config.json`. A second daemon started on the same folder, even
in the same instant, fails to get the lock and exits with "another hangard already serves
<state>" having written nothing but the empty lock file. The operating system releases the
lock when the process ends, however it ends, so a daemon that crashed never blocks the next.

## Stopping

The daemon is what keeps every program alive, so `hangard stop` refuses while any session is
awake and names the awake sessions. `hangard stop --force` stops anyway: the daemon saves
`config.json`, ends every running program, answers the command, sends every client a `bye`
message and exits. Each session is still in `config.json` and comes back asleep on the next
start, its Claude conversation resumable. Sleeping sessions lose nothing either way. The
command waits up to 10 seconds for the daemon to stop answering before it reports success.
A client that connects while the daemon is saying goodbye gets `bye` in place of `welcome`.

## Several clients on one session

The terminal takes the size of the client that typed into it last. Whenever that size
changes, every client attached to the session gets a `resized` message with the new columns
and rows, sent before any output drawn at the new size, so each client resizes its own
emulator and its grid keeps matching the daemon's. Waking a sleeping session sends the same
message to every client attached to it, with the size the terminal started at.

## A client that stops reading

The daemon never waits for a client. Each client has an outgoing queue bounded at 8 MiB of
encoded frames (`QUEUE_BYTES` in `src/outbox.rs`). When a session's output would pass the
bound, the daemon drops what it still had of that session for that client and drops the
session's further output for it. Once the client has read everything left, it gets a
`redraw` message for the session and a fresh snapshot of the screen, then live output again.
The program, the daemon's own copy of the screen and every other client are unaffected.

Snapshots are never cut, so the queue can hold one snapshot per attached session above the
bound. Messages are never dropped one by one; a client whose unread messages alone pass twice
the bound gets a `bye` message and nothing after it.
