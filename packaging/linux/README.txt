HANGAR FOR LINUX

Hangar runs several coding agent sessions side by side, each in its folder or git worktree, and
shows which one is working, which finished and which needs you. The sessions keep running when
you close the window, because a separate program, hangard, owns them.


BEFORE INSTALLING

1. A 64-bit (x86_64) desktop Linux with glibc 2.35 or newer (Ubuntu 22.04, Debian 12,
   Fedora 36 or later).
2. git.
3. A coding agent you can already run in a terminal, such as Claude Code.
4. WebKitGTK 4.1, for artifact pages in their own window:
   apt install libwebkit2gtk-4.1-0, dnf install webkit2gtk4.1 or pacman -S webkit2gtk-4.1.


INSTALL (no root)

1. Unpack the tarball:  tar xf Hangar-linux-*.tar.gz
2. Run:                 ./Hangar-linux-*/install.sh
3. Open Hangar from the applications menu, or run hangar-open.

Programs go to ~/.local/lib/hangar, links to ~/.local/bin, and hangard becomes a systemd user
service that starts at every login. The installer also adds the Claude Code hooks to
~/.claude/settings.json, keeping a backup; pass --no-hooks to skip that.

To upgrade, run the install.sh of a newer tarball.


UNINSTALL

~/.local/lib/hangar/uninstall.sh

Your settings and conversations stay in ~/.config/hangar and ~/.local/state/hangar.


IF SOMETHING FAILS

- The window says it cannot reach hangard: systemctl --user status hangard
- hangard's log: journalctl --user -u hangard
