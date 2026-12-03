HANGAR FOR MACOS

Hangar runs several coding agent sessions side by side, each in its folder or git worktree, and
shows which one is working, which finished and which needs you. The sessions keep running when
you close the window, because a separate program, hangard, owns them.

This is an early macOS build for Apple Silicon (M1 or later). Some features that rely on Linux
or Windows tools do not work yet: desktop notifications, pasting images, the file picker,
dictation and "open in" for folders and links. See docs/install.md in the repository.


BEFORE INSTALLING

1. macOS 12 or later on Apple Silicon.
2. git (xcode-select --install gives you one).
3. A coding agent you can already run in Terminal, such as Claude Code.


INSTALL (no administrator password)

1. Open the .dmg.
2. Control-click Install.command and choose Open. macOS warns that it comes from an
   unidentified developer, because this build is not signed by Apple yet; choose Open.
   On macOS 15, if there is no Open button: System Settings, Privacy & Security, scroll down
   and click "Open Anyway".
3. Hangar opens when the installer finishes. Later, find it in Launchpad or Applications.

Hangar.app goes to /Applications (or ~/Applications), hangard becomes a launchd agent that
starts at every login, and the hangar command is linked into ~/.local/bin. The installer also
adds the Claude Code hooks to ~/.claude/settings.json, keeping a backup.

To upgrade, run the Install.command of a newer disk image.


UNINSTALL

Run Uninstall.command from the disk image, or the copy in
Hangar.app/Contents/Resources/Uninstall.command. Your settings and conversations stay in
~/Library/Application Support/hangar and ~/.local/state/hangar.


IF SOMETHING FAILS

- The window cannot reach hangard: launchctl kickstart gui/$(id -u)/app.hangar.hangard
- hangard's log: ~/.local/state/hangar/hangard-launchd.log
