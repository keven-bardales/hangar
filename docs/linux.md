# Moving Linux to the session daemon

Hangar is `hangard`, a daemon that owns every terminal so a session survives closing or
crashing its window, and `hangar-next`, the GPU-drawn window that connects to it. The GTK window
that Linux ran before was removed from the repository. This page is what to run on a Linux
machine that still has the GTK Hangar installed, to move it to the daemon with the sessions you
had on Windows. For a fresh install, see [install.md](install.md). [daemon.md](daemon.md) explains how the daemon works.

Until you run the switch step, nothing here replaces the installed Hangar: the new programs go
to `~/.local/lib/hangar-next`, beside it.

## Before you start

- **CI is green.** The workflow "Hangar on Linux", job "daemon and clients", builds and tests the
  daemon and the window on Ubuntu 26.04 for every push to `main`.
  Check that the commit you are about to pull passed:
  `gh run list --workflow ci.yml --branch main --limit 1`.

## Steps

Run these in a terminal outside Hangar, since step 4 closes it.

1. Bring Windows' conversations, memory and session list to this machine:

   ```sh
   python ~/code/claude-sync/claude_sync.py sync
   ```

2. Put the branch in its own worktree, so building it never touches the `hangar` you run today:

   ```sh
   cd ~/code/hangar
   git fetch origin
   git worktree add ~/code/hangar-next main \
     || git -C ~/code/hangar-next pull --ff-only
   ```

3. Install the libraries the new window draws with, then build and install the new programs.
   The build takes several minutes:

   ```sh
   sudo apt install libxkbcommon-dev libwayland-dev libvulkan-dev libfontconfig1-dev \
     libwebkit2gtk-4.1-dev
   ~/code/hangar-next/packaging/install-daemon.sh
   ```

   This copies `hangard`, `hangar-next` and the `hangar` command to `~/.local/lib/hangar-next`, links
   `hangard` and `hangar-next` into `~/.local/bin`, adds "Hangar Next" to the applications menu
   and installs `hangard.service` in `~/.config/systemd/user`, disabled. At the end it lists the
   optional programs below that are missing.

   hangar-next starts without these, but each feature in the table needs its program. When one
   is missing, the window says so once, in Spanish, with the package to install:

   | Program | Needed for | apt package | dnf package |
   | ------- | ---------- | ----------- | ----------- |
   | `wl-paste` | pasting pictures and copied files on Wayland | `wl-clipboard` | `wl-clipboard` |
   | `xclip` | the same on X11 | `xclip` | `xclip` |
   | `zenity` or `kdialog` | the chat's "attach a file" dialog | `zenity` / `kdialog` | `zenity` / `kdialog` |
   | `notify-send` | desktop notifications, with a click that opens the session | `libnotify-bin` | `libnotify` |
   | `gdbus` | taking a notification off the desktop when its session is opened | `libglib2.0-bin` | `glib2` |
   | `systemd-inhibit` | the "☕" switch that keeps working with the lid closed | `systemd` | `systemd` |
   | `xdg-open` | opening folders and links | `xdg-utils` | `xdg-utils` |

   "Open in" picks the first installed program of each kind: the editor is `code`, `codium`,
   `zed`, then `$VISUAL`; the file manager is `nautilus`, then `xdg-open`; the terminal is
   `ptyxis`, `gnome-terminal`, `konsole`, `kgx`, `x-terminal-emulator`, then `xterm`.

   Started from the applications menu, hangar-next writes its messages to
   `~/.local/state/hangar/hangar-next/hangar-next.log`; started from a terminal, they stay there.

4. Close Hangar, then add the Windows sessions to this machine's session list:

   ```sh
   python ~/code/claude-sync/claude_sync.py hangar-import
   ```

   It adds every Windows session whose folder also exists here, paused, with its Claude
   conversation, and says how many it skipped because the folder is missing. A missing worktree
   comes over with `claude_sync.py work` and `claude_sync.py restore <folder>`; run
   `hangar-import` again afterwards. Do this before the switch: once `hangard` runs, it owns
   `config.json`, and an import written behind its back is lost on its next save.

5. Optional, to try it before switching: run the daemon on a copy of the session list. The real
   `config.json` is not touched.

   ```sh
   hangard import --profile ~/hangar-trial
   hangard --profile ~/hangar-trial &
   hangar-next --profile ~/hangar-trial
   ```

   When you are done, `hangard stop --force --profile ~/hangar-trial`.

6. Switch:

   ```sh
   ~/code/hangar-next/packaging/install-daemon.sh switch
   ```

   This points `hangar` at the new build, so the hooks inside your sessions talk to the daemon;
   makes the Hangar menu entry open `hangar-next`; sets
   `HANGAR_BACKEND=daemon` for programs started after your next login; and enables
   `hangard.service`, which starts the daemon now and at every login. Open "Hangar Next" or
   "Hangar" from the applications menu.

## Check

- `systemctl --user status hangard` says active, and the window lists your sessions.
- A session imported from Windows wakes in its folder and Claude resumes its conversation.
- Closing the window and opening it again finds the same terminals still running.
- `hangar sessions` inside a session lists the daemon's sessions.

If a session started by the daemon cannot find `claude` or another program, compare
`systemctl --user show-environment` with your terminal's `env`: the daemon starts through a login
shell, so a program added to `PATH` only in `~/.bashrc` may be missing.

## Every day after the switch

`claude_sync.py sync` works as before. `claude_sync.py hangar-import` checks only for a process
named `hangar`, not for `hangard`, so stop the daemon before importing and start it again after:

```sh
systemctl --user stop hangard     # saves config.json; sessions come back asleep
python ~/code/claude-sync/claude_sync.py hangar-import
systemctl --user start hangard
```

Stopping the daemon ends the programs in every session. Each one comes back asleep with its
conversation resumable, but work in progress inside a terminal is interrupted.

## Going back

```sh
~/code/hangar-next/packaging/install-daemon.sh rollback
```

It refuses while a session is awake and names them; `rollback --force` ends them. It disables
`hangard.service` and puts back the previous `hangar` and its menu entry. The old Hangar reads
the same `config.json`, so the sessions are all there. Log out and in again to drop
`HANGAR_BACKEND` from the environment.
