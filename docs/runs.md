# Runs: what the agents are running

Agents run tests, builds, installs and browsers on your machine. When several agents do it at
once, memory fills up and everything slows down, the window included. This page explains how
Hangar shows those commands, so you can see at any moment what runs, for whom, since when and
how much memory it takes.

## The queue Hangar reads

Hangar does not run these commands itself. They go through a queue on the machine that lets one
heavy command run at a time. Today that queue is a Claude Code hook, `heavy-queue.mjs`: before
an agent's heavy Bash command runs, the hook waits its turn in arrival order and waits until the
machine has room for the command's estimated memory. The queue keeps its state in a folder,
`~/.cache/claude-heavy-queue`, or the one `HEAVY_QUEUE_DIR` names:

- `slot.json` is the command running now: the shell that runs it (`pid`), the command, the
  estimated memory class and size (`kind`, `mb`), its folder (`cwd`), the Hangar pane of the
  agent (`pane`, its `HANGAR_PANE_ID`) and when it began (`since`).
- `tickets/<time>-<pid>.json` are the commands waiting, one file each, oldest first. Tickets
  written by an older queue are empty files: Hangar then knows only when they were queued.

No file says when a command ended: a run ends when the shell that ran it exits. Hangar reads
this folder and never writes or deletes anything in it. A file whose process is gone, or a
ticket older than 20 minutes, is stale and left out.

## What Hangar keeps

`hangard`, the daemon, reads the folder every 2 seconds. When the folder is empty that costs one
file check and one directory listing. For each command it keeps:

- the command, its estimated memory and the session it belongs to, found by its pane id;
- its state: **en cola #n** while it waits behind others, **esperando memoria** when it is
  first in line and nothing runs (the queue waits until the machine has room), **corriendo**,
  then **terminó**, or **salió de la cola** when it left without running (it gave up after 15
  minutes, or its shell was closed);
- when it was queued, when it began and when it ended;
- the memory its shell and every process under it take now, and the most they took. On Windows
  that is each process's working set, on Linux and macOS its resident memory.

It also reads the machine's total and available memory and how busy the processor is. macOS
gives the memory (available is `kern.memorystatus_level` percent of the total) but not the
processor yet.

The last 50 finished runs are kept in `runs.json` in the profile's state folder
(`~/.local/state/hangar/runs.json` by default), so they survive a restart of the daemon. A run
that was running when the daemon restarted is found again in the folder, but the peak memory
measured before the restart is lost.

## Where you see it

- **The sidebar's last line** says what runs and waits now and the memory it takes, for
  example `1 corriendo · 2 en cola · 6,1 GB`, or `Sin corridas`. Clicking it opens "Corridas".
- **"Corridas"** opens from that line, from `Ctrl+K` (type "corridas") or with the leader key
  followed by `x` (`Ctrl+. x`). The top shows the machine's memory and processor. Each row shows
  the state, the command (hover it for the whole command), the session that ran it, how long it
  waited and ran, and its memory now and at most against the estimate. Clicking a row, or
  `Enter` on it, opens that session; `j` and `k` move, `Esc` closes. Finished runs follow, with
  how long they took and their peak memory.
- **`hangar runs`** prints the same as a table, and `hangar runs --json` prints it as JSON, so
  an agent can answer "what is running" itself. When `hangard` does not answer, the command
  reads the queue's folder directly and says so: it then has no finished runs and no session
  names.

The window only redraws for runs while one runs or waits and its time is on screen, once a
second; with nothing running it is not redrawn for them.

## For agents and scripts

`hangar runs --json` prints an object with `runs`, `machine` and `at_ms` (epoch milliseconds).
Each run has `id`, `state` (`queued`, `waiting-memory`, `running`, `finished` or `left`),
`position` while queued, `command`, `pid` (the shell), `kind`, `estimate_mb`, `cwd`, `pane`,
`session` (`id`, `title`, `folder`), `queued_ms`, `started_ms`, `ended_ms`, `memory_mb` and
`peak_mb`. Any of them may be `null` when the queue did not say. `machine` has `total_mb`,
`available_mb` and `cpu_percent`.

Clients of the daemon ask with the `runs` message; with `follow: true` the daemon also sends
every change after it (see `crates/hangar-proto`).

## Planned: a queue that ships with Hangar

Today the queue exists only on machines with the Claude Code hooks that create it, so a new
Hangar user sees "Sin corridas" forever. The next step is for Hangar to ship its own queue:

- `hangar hooks install` adds the guard to the agent's settings, next to the state hooks it
  already installs, so every heavy command of every agent waits its turn the same way.
- The queue keeps the same folder format, so this page and the window need no change, and
  machines that already have the hook keep working.
- The memory estimates per kind of command become a setting, since they depend on the machine.

This is not built yet.
