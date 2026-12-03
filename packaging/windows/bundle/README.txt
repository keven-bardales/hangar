HANGAR FOR WINDOWS

Hangar is a window for working with several Claude Code sessions at once: each session runs in
its folder or git worktree, and the list on the left tells you which one is working, which
finished and which needs you. Sessions keep running when you close the window, because a
separate program, hangard, runs them and starts by itself when you sign in to Windows.


BEFORE INSTALLING

1. 64-bit Windows 10 or 11.

2. Git for Windows: https://git-scm.com/download/win
   The installer's default options are fine.

3. Claude Code, signed in to your account: https://docs.claude.com/claude-code
   Open a terminal, type "claude" once and sign in. Hangar uses that same account.

4. Optional: Python 3 (https://www.python.org). With it, Hangar names each session after the
   first thing you ask in it. Without it, you name them yourself.


INSTALL

1. Unpack the zip into any folder (right click, "Extract All").
2. Double click Install.cmd (Instalar.cmd is the same installer).
   If Windows SmartScreen says it protected your PC, click "More info" and then "Run anyway".
   This build is not signed yet, so Windows does not know its publisher.
3. Hangar opens when it finishes. Later, find it in the Start menu by typing "Hangar".

It asks for no administrator rights. The programs go to %LOCALAPPDATA%\Programs\Hangar, and you
can delete the unpacked folder afterwards.

To upgrade, install a newer zip the same way: it replaces the previous version and your
sessions stay.


FIRST STEPS

- "+ sesión" opens Claude Code in a folder, or in a chat with no folder.
- "+ worktree" creates a new branch of a repository in its own folder and opens a session there.
- Ctrl+K searches sessions, files and actions.
- Each session can be shown as a terminal or as a conversation.


WHAT CHANGES ON YOUR COMPUTER

- The "hangar" command is available in new terminals.
- Claude Code's settings (~\.claude\settings.json) get a few hooks that tell Hangar when a
  session works, finishes or needs you. A copy of that file is saved beside it first, as
  settings.json.bak-hangar-<number>. Outside Hangar those hooks do nothing.
- hangard starts when you sign in to Windows.


UNINSTALL

Double click Uninstall.cmd (or Desinstalar.cmd) in %LOCALAPPDATA%\Programs\Hangar. It removes
the programs, the hooks and the shortcuts. Your settings and conversations stay in
~\.config\hangar and ~\.local\state\hangar in case you install it again.


IF SOMETHING FAILS

- The window says it has no connection with hangard: open the Start menu, type
  "shell:startup" and double click "hangard".
- hangard writes its log to ~\.local\state\hangar\hangard.log.
