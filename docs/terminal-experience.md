# Terminal experience: links that open, text you can find, and output you can trust

> The GTK window this document compares against was removed on 2026-12-02 (`docs/decisions.md`,
> "The GTK window is removed; hangar-next is the app"). What it says about that window is history.

The user spends the day in Hangar's terminals reading Claude Code. Claude Code prints things he
wants to act on: a pull request URL after `gh pr create`, `src/app.rs:2046` in a summary of
what it changed, a long `https://...` that wraps onto a second row. Today in hangar-next a
Ctrl+click opens only an `http(s)` URL that fits on one row, nothing shows that it is a link
before the click, a file path opens nothing, and there is no way to search the scrollback.
Claude Code's own `/copy` does nothing in hangar-next, while the GTK window copies.

This document records what the terminal of hangar-next lacks (with file and line, from the
working tree of 2026-11-28; lines drift, search for the named function), what Claude Code
actually sends a terminal, what WezTerm, Ghostty, Kitty, Windows Terminal, Warp and VS Code
do, and the improvements ordered by how much they help the user. Items marked **must-have** are
needed before he moves from the GTK window to hangar-next (task T19 in
`odd/tasks/session-daemon.md`). The interaction bugs already listed in `docs/client-bugs.md`
are not repeated; this document points to them by number.

## What Claude Code sends to the terminal

These facts come from reading the strings of the installed Claude Code 2.1.332 binary
(`~/.local/bin/claude.exe`) and its documentation, because the public changelog does not
describe them.

- **Hyperlinks (OSC 8) are sent only to terminals Claude Code trusts.** It writes
  `ESC ] 8 ; ; <uri> BEL <text> ESC ] 8 ; ; BEL` when `FORCE_HYPERLINK` is set to a non-zero
  value, or `TERM_PROGRAM` is one of `ghostty`, `Hyper`, `kitty`, `alacritty`, `iTerm.app`,
  `iTerm2`, `rex`, `WarpTerminal`, or `WT_SESSION` is set outside tmux, or `TERM` contains
  `kitty`. Hangar sets only `TERM=xterm-256color` and `COLORTERM=truecolor`
  (`crates/hangar-core/src/pane.rs:133`), so a session gets no OSC 8 links, except by accident
  when Hangar was started from Windows Terminal and inherited `WT_SESSION`.
- **File links use `file://` URIs.** The binary builds them as `"file://" + path` with the
  path's characters percent-encoded, so on Windows they look like `file:///C:/Users/...`.
  User reports on the Claude Code issue tracker say file paths are wrapped in tool call
  headers but not always in the body of an answer, so plain-text path detection is still
  needed ([search of Claude Code issues on OSC 8](https://github.com/anthropics/claude-code/issues?q=OSC+8)).
- **Plain text paths look like `path:line`** (`src/app.rs:42`), sometimes `path:line:col` or a
  range `path:10-20`, relative to the session's folder.
- **Notifications.** Claude Code sends a desktop notification only to Ghostty, Kitty and
  iTerm2, a bell character when `preferredNotifChannel` is `"terminal_bell"`, and nothing in
  any other terminal
  ([terminal configuration](https://code.claude.com/docs/en/terminal-config#get-a-terminal-bell-or-notification)).
  Hangar already learns "working", "waiting" and "done" from Claude Code's hooks
  (`docs/hooks.md`), so it does not need these.
- **Probes at start.** Claude Code asks the terminal about XTVERSION, the kitty keyboard
  protocol (`CSI ? u`), synchronized output (DECRQM 2026), kitty graphics, pixel mouse
  reports and `OSC 7501 ; ?`, a "Program Status Protocol" its docs describe as a way for a
  terminal to show whether each session is working, waiting or done
  ([session status](https://code.claude.com/docs/en/terminal-config#see-session-status-in-your-terminal)).
  The daemon's emulator answers these, since it owns the program's terminal.
- **Clipboard.** `/copy` writes the clipboard with OSC 52.
- **No images.** Claude Code's own output uses no image protocol; only a mod's `Image`
  element uses kitty graphics.

## What alacritty_terminal 0.26 gives and what it does not

- **Gives:** a `Hyperlink` (id and URI) on every cell written inside an OSC 8 sequence
  (`Cell::hyperlink()`), regex search over the grid that follows wrapped rows
  (`RegexSearch`, `Term::search_next`, `regex_search_left/right`), word selection by
  separator characters (`semantic_search_left/right`, separators
  `` ,│`|:"' ()[]{}<>\t ``), OSC 52 as `Event::ClipboardStore`, the bell, the title, the
  kitty keyboard protocol behind `Config::kitty_keyboard` (off in Hangar,
  `crates/hangar-core/src/terminal/session.rs:143`), and per-line damage tracking.
- **Does not give:** OSC 7 (current directory), OSC 133 (prompt marks), OSC 9, 99 and 777
  (notifications) and OSC 7501. The `vte` 0.15 parser hands them to `unhandled` and drops
  them. There is no image support (sixel, kitty graphics, iTerm2 inline images).

## What is wrong or missing today in hangar-next

| Problem | Evidence | What the user sees |
| --- | --- | --- |
| Only `http(s)` URLs on one row are links | `url_at` reads one row of text (`crates/hangar-next/src/terminal_view.rs:54`, called with `row_text(line)` at `crates/hangar-next/src/app.rs:2046`) | A long PR URL that wraps opens cut in half, or not at all |
| OSC 8 links are ignored | `Screen::view` and `glyph` never read `cell.hyperlink()` (`crates/hangar-next/src/screen.rs:230`, `:268`) | A link whose text is not the URL, such as a file name, does nothing |
| File paths open nothing | No path detection anywhere in the terminal | `src/app.rs:42` in an answer has to be typed into quick open |
| Nothing shows a link before the click | `mouse_interaction` always returns the text cursor (`terminal_view.rs:283`); no hover state | He cannot tell whether Ctrl+click will do anything |
| `/copy` does nothing | `screen::notify` drops `Notice::Copy` (`screen.rs:41`); `hangar-client` raises it as `Event::Copy { session, text }`, which the app ignores; the GTK widget copies (`src/terminal/own.rs:444`) | Claude Code says "copied" and the clipboard is unchanged |
| No search in the scrollback | No find bar in `terminal_view.rs` or `app.rs`; the GTK own terminal has none either (`docs/client-parity.md`, Terminal) | Finding an error from ten minutes ago means scrolling |
| Underline styles and colors collapse | `glyph` keeps one `underline` flag for every style (`screen.rs:295`) and `paint` draws one line in the text color | Curly or colored underlines Claude Code and linters use look like plain underlines |
| Ligatures are probably on | Runs of ASCII are shaped together with `Shaping::Advanced` (`terminal_view.rs:389`, `paint.rs:47`), and JetBrains Mono draws `->`, `=>`, `!=` as ligatures | Code in a diff may show `≠` where the file has `!=`; to confirm with a screenshot |
| Every change repaints the whole pane | `attached.view = attached.screen.view()` rebuilds every cell, then the whole canvas cache is cleared (`app.rs:812`) | Not measured yet; Claude Code's spinner redraws the pane about ten times a second |

Already tracked in `docs/client-bugs.md` and not repeated below: copy on select and middle
click (16), scrollbar and pixel scrolling (18), mouse reports to programs (10), cursor shapes
(11), paste scrolling to the bottom (12), IME and the emoji panel (23), the drop target (19),
font zoom on Latin American layouts (15), and the missing right-click menu items and
Ctrl+Insert / Shift+Insert.

## What the reference terminals do

- **VS Code** detects four kinds of link in priority order: URLs, file paths, folders, and
  plain words as a fallback. File links accept `file:1:2` and `file:line 1, column 2`.
  Hovering underlines a link and Ctrl+click opens it; word links show nothing until Ctrl is
  held. "Open Detected Link" (Ctrl+Shift+O in the terminal) lists every link on screen in a
  picker. Ctrl+F searches the terminal
  ([terminal basics](https://code.visualstudio.com/docs/terminal/basics)). Its shell
  integration marks each command, lets Ctrl+Up and Ctrl+Down jump between them and shows a
  dot per command beside the scrollbar
  ([shell integration](https://code.visualstudio.com/docs/terminal/shell-integration)). A
  minimum contrast ratio, 4.5 by default, brightens text that would be hard to read
  ([appearance](https://code.visualstudio.com/docs/terminal/appearance)).
- **WezTerm** turns text into links with a list of regular expressions the user can extend
  (`hyperlink_rules`), and "Quick Select" puts a one- or two-letter label on every URL, path
  and hash on screen so one keystroke copies it
  ([hyperlink rules](https://wezterm.org/config/lua/config/hyperlink_rules.html),
  [quick select](https://wezterm.org/quickselect.html)).
- **Kitty** has the "hints" kitten: a key labels every URL, path, line or word on screen and
  the label opens or copies it, with a `path:line` mode that opens an editor at the line
  ([hints](https://sw.kovidgoyal.net/kitty/kittens/hints/)). Its shell integration jumps
  between prompts and selects the last command's output
  ([shell integration](https://sw.kovidgoyal.net/kitty/shell-integration/)).
- **Ghostty** underlines OSC 8 links and detected URLs on hover with the modifier held and
  shows the target in a corner; its shell integration reports the directory and prompt marks
  ([configuration reference](https://ghostty.org/docs/config/reference),
  [shell integration](https://ghostty.org/docs/features/shell-integration)).
- **Windows Terminal** marks prompts with OSC 133, scrolls between marks, selects a command's
  output and shows marks on the scrollbar
  ([shell integration](https://learn.microsoft.com/en-us/windows/terminal/tutorials/shell-integration));
  it can also adjust colors that are indistinguishable from the background
  ([profile appearance](https://learn.microsoft.com/en-us/windows/terminal/customize-settings/profile-appearance)).
- **Warp** groups each command and its output into a "block" you can select, copy and jump
  between ([blocks](https://docs.warp.dev/terminal/blocks)).
- The OSC 8 specification also defines the hover behavior: cells with the same `id` underline
  together ([hyperlinks in terminal emulators](https://gist.github.com/egmontkob/eb114294efbcd5adb1944c9f3cb5feda)),
  and OSC 133 comes from FinalTerm's semantic prompts
  ([proposal](https://gitlab.freedesktop.org/Per_Bothner/specifications/blob/master/proposals/semantic-prompts.md)).

## The improvements, ordered by payoff

### 1. One link model, with hover and Ctrl+click (must-have)

**Behavior.** A link is any of three things: a cell with an OSC 8 hyperlink, a URL detected in
the text (`https://`, `http://`, `file://`, `mailto:`), or a file path (item 2). Holding Ctrl
over a link underlines all of it, across wrapped rows and, for OSC 8, every cell with the same
id, and turns the pointer into a hand. After 500 ms (the same delay as bug 9) a tooltip shows
the target, for example `Ctrl+clic abre https://github.com/o/r/pull/7` or
`Ctrl+clic abre src/app.rs, línea 42 · Ctrl+Shift+clic en VS Code`. Ctrl+click opens it. A
plain click keeps selecting text, so selecting a URL to copy it never opens a browser by
mistake; this is VS Code's and Windows Terminal's rule.

**Mouse and keyboard.** Ctrl+hover shows, Ctrl+click opens, Ctrl+Shift+click opens a file
outside Hangar (VS Code at the line, or the system program). When a program has the mouse
(Claude Code in fullscreen mode, vim, lazygit), Ctrl+click on a link is still Hangar's and is
not reported to the program. Claude Code fixed "Ctrl+click opening a link twice in GNOME
Terminal" in 2.1.328, which shows that a terminal and the program opening the same click is
a real failure. The right-click menu (`term_menu_view`, `crates/hangar-next/src/app/shell.rs:818`) gains
"Abrir enlace" and "Copiar enlace" when the click was on a link.

**What alacritty_terminal gives.** `Cell::hyperlink()` with id and URI, and
`RegexSearch` / `regex_search_left` and `regex_search_right`, which follow `WRAPLINE` so a
wrapped URL is found whole.

**What we build.**

- `Glyph` gets an optional link index into a per-view table of URIs, filled from
  `cell.hyperlink()` in `Screen::view`.
- A `links` module in hangar-next (no iced types) that, given the view, returns link spans:
  OSC 8 spans first, then regex matches of URLs and paths over the visible lines, wrapped
  rows joined. It replaces `url_at`, keeps its trailing-punctuation rule, and keeps a closing
  bracket when the URL opened one (`https://en.wikipedia.org/wiki/Rust_(language)`).
- Hover state in `terminal_view::State` (the span under the pointer while Ctrl is held),
  drawn as an underline in `paint`, plus a pointer change in `mouse_interaction`.
- `session_env` adds `FORCE_HYPERLINK=1`, so Claude Code sends OSC 8 to every Hangar
  terminal, and drops an inherited `WT_SESSION`, so programs do not think they run in Windows
  Terminal. This changes what Claude Code prints, so it ships in the same change as OSC 8
  support in both clients, or the GTK window shows nothing for those links. Done in
  `crates/hangar-core/src/pane.rs`; the GTK window and hangard both start sessions through it.
- `hangard`'s snapshot (`crates/hangard/src/render.rs`) writes each cell's hyperlink back as
  OSC 8, so a client that attaches later keeps the links. Done: the id goes too, so a wrapped
  link stays one link, and the snapshot closes the last link so live output is not part of it.
- Opening goes through one function: `http(s)` and `mailto:` to the browser (today's
  `open_url`, `app.rs:613`), `file://` and paths to item 2. Only these schemes open; any other
  scheme in an OSC 8 link is shown in the tooltip and refused, because a program can put any
  URI in a link.

**Windows and Linux.** On Windows `open_url` uses `explorer.exe`, which also accepts
`file://`; on Linux `xdg-open`. Neither should ever receive a non-web scheme from a link.

**Test idea.** Feed `ESC]8;;https://a.io/x BEL texto ESC]8;; BEL` into a detached `Screen`
and assert the span covers `texto` with that URI; feed a URL longer than the width and assert
one span over two rows; feed `ESC]8;;javascript:x BEL` and assert it is refused. A
`render.rs` round trip test: snapshot a term with a link, feed the bytes into a fresh term,
compare `hyperlink()` on every cell.

### 2. File paths open in Hangar's editor at the line (must-have)

**Behavior.** `src/app.rs:42`, `src/app.rs:42:7`, `src/app.rs(42,7)`, `./x.ts`, absolute
paths, `C:\Users\...\x.rs:12`, Git Bash's `/c/Users/...` and `file:///C:/...` become links when
the file exists. Ctrl+click opens the file in Hangar's editor tab at that line and column
(`docs/files-experience.md`, the editor and its `Place` type in
`crates/hangar-proto/src/code.rs:94`). A range `path:10-20` opens at line 10. A folder opens
the explorer on it. Until hangar-next's editor tab exists, the fallback is today's
`attach::open_at` (`crates/hangar-next/src/chat/attach.rs:195`), which opens VS Code with
`--goto`.

**What we build.** Reuse `attach::split_line` (`attach.rs:178`) for `:line:col`, and add the
`(line,col)` and range forms there so chat links and terminal links read paths the same way.
A relative path resolves against the session's current directory (item 6), else its worktree
folder. Existence is checked off the UI thread with a small cache per session, so hover never
waits on the disk; paths that do not exist are not links, which is what keeps false
positives such as `version:2` out.

**Windows and Linux.** On Windows accept both slashes, drive letters, `/c/` Git Bash paths
(convert to `C:\`) and percent-decoded `file:///C:/`. On Linux expand `~/`.

**Test idea.** A table test of the parser over each form, and a test with a temporary
worktree that only existing files become spans.

### 3. Search in the scrollback (must-have)

**Behavior.** A find bar at the top right of the pane: type, every match on screen is
highlighted, the current one stronger, Enter goes to the previous match (up, since he is
usually looking for something older), Shift+Enter to the next, a counter "3 de 17", Esc
closes and returns to the live screen. Options for case and regular expression. The scrollbar
of bug 18 shows a mark per match.

**Keys.** Ctrl+F must keep reaching the program (readline moves forward a character, Claude
Code and LazyVim use it). Ctrl+Shift+F already searches the worktree's files. Proposal: the
leader chord `Ctrl+.` then `/`, plus Ctrl+Shift+F while a terminal has the keyboard if the user
prefers one chord; this is the open question at the end.

**What alacritty_terminal gives.** `RegexSearch::new`, `Term::search_next` with direction and
wrapped rows; it scrolls the grid with `scroll_to_point`.

**What we build.** The bar (an iced overlay on the pane), the highlighted spans passed into
`paint` like the selection, and debounced search (about 100 ms) so the 5000 lines of
scrollback (`SCROLLBACK_LINES`) are not searched on every keystroke.

**Test idea.** A detached screen with 200 numbered lines, search `line 1[0-9]`, assert the
count and that Enter moves the view to the previous match.

### 4. `/copy` and OSC 52 write the clipboard (must-have)

**Behavior.** When the program writes the clipboard with OSC 52, the focused window copies,
as the GTK widget does today. Reading the clipboard (OSC 52 `?`) stays refused, since a
program could read passwords.

**What we build.** Pass `Notice::Copy` through `hangar-client` and `screen::notify` to the app,
which runs `iced::clipboard::write`. Only the client that has the keyboard on that session
copies, so two windows attached to one session do not fight. The client half is done:
`hangar-client` raises `Event::Copy { session, text }` for every OSC 52 write, besides
passing `Notice::Copy` to the screen's own notify as before.

**Test idea.** Feed `ESC]52;c;<base64 of "hola"> BEL` into a detached screen and assert the
app receives a copy message with `hola`.

### 5. Keyboard link picker (should-have)

**Behavior.** One chord labels every link on screen with one or two letters, as Kitty's hints
and WezTerm's Quick Select do. Typing a label opens it; typing it with Shift copies it; Esc
cancels. The user works from the keyboard, and this opens the PR URL Claude Code just printed
without touching the mouse.

**Keys.** Proposal: the leader `Ctrl+.` then `o`, and Ctrl+Shift+J while a terminal has the
keyboard (free today in `README.md`'s key table).

**What we build.** The labels over the spans from item 1, drawn in `paint`; no new detection.

**Test idea.** A screen with three links gets labels `a`, `s`, `d`, and typing `s` opens the
second.

### 6. Shell integration: current directory and prompt marks (should-have)

**Behavior.** With OSC 7 the terminal knows the shell's current directory, so relative paths
resolve after a `cd`, and "Abrir terminal acá" or the explorer can follow it. With OSC 133
each command is marked: Ctrl+Up and Ctrl+Down jump to the previous or next prompt on the
primary screen (VS Code's keys; on the alternate screen the keys go to the program), a
right-click on a command's output offers "Seleccionar la salida de este comando" and "Copiar
la salida", and the scrollbar shows a mark per command, red when it failed.

**What we build.** alacritty_terminal drops these sequences, so `hangar-core`'s
`Session::feed` (`crates/hangar-core/src/terminal/session.rs:188`) needs a small scanner in
front of the parser that records them against grid lines, shared by the daemon and both
clients. Hangar writes the shell's start script itself (`shell_start`,
`crates/hangar-core/src/pane.rs:167`), so it can add the hooks: `PROMPT_COMMAND` for Git Bash
and Linux bash, and a wrapped `prompt` function for PowerShell. Claude Code does not send OSC
133, so this helps the shell left after Claude Code exits and the plain shell sessions, not
the Claude Code conversation itself.

**Test idea.** Feed `ESC]133;A BEL $ ls ESC]133;C BEL ... ESC]133;D;1 BEL` twice, assert two
marks with the second failed, and that jumping from the bottom lands on the second prompt.

### 7. Jump between Claude Code turns (could-have)

**Behavior.** In a Claude Code session, the same Ctrl+Up and Ctrl+Down jump to the previous or
next message the user wrote, since Claude Code sends no prompt marks.

**What we build.** A detector for the rows Claude Code draws for a user message (the `>`
marker on the `userMessageBackground` color). This is a guess about Claude Code's layout and
can break when Claude Code changes it, so it ships behind its own tests with captured output
and falls back to doing nothing.

### 8. Text that reads right: underline styles, contrast, no ligatures (should-have)

**Behavior.**

- Underlines keep their style (single, double, curly, dotted, dashed) and their color
  (`SGR 58`), which alacritty_terminal stores in `Flags` and `cell.underline_color()`.
- A minimum contrast of 4.5 to 1 between text and its background, as VS Code does by default:
  a color below it is lightened or darkened until it passes. Claude Code's dimmed hints and
  `DIM` text (drawn at two thirds of the color, `screen.rs`, `dim`) are the cases to check.
- Ligatures off: draw `->` as two characters, so code and diffs show exactly what the file
  has. iced's `Text` takes no font features, so `paint::runs` breaks a run between the
  characters that JetBrains Mono joins (`-`, `=`, `!`, `<`, `>`, `|`, `&`, `:`, `.`, `/`, `*`).

**Test idea.** A unit test that every ANSI color of both themes against the background, and
`DIM` of each, passes 4.5 to 1 after adjustment; a `paint` test that `a != b` yields no run
holding `!=`.

### 9. Repaint only what changed (measure first)

**Behavior.** A session streaming output, or Claude Code's spinner, redraws only the changed
rows. The user runs many sessions, and the machine is shared with other heavy work.

**What we build.** First measure the frame time of a 200-column pane during a Claude Code
answer. If it matters: take alacritty_terminal's per-line damage, keep the shaped text of
unchanged rows (one geometry per row instead of one cache per pane), and rebuild only damaged
rows. A glyph atlas is iced's job (its text renderer already caches glyphs).

### 10. Bell, notifications and the program status protocol (later)

Hangar's hooks already say when Claude Code needs the user, so OSC 9, 99 and 777 add little.
Two small items: a visual bell (a short flash of the pane's header) when a program sends BEL
in a pane that is not on screen, and, once its specification is public, answering
`OSC 7501 ; ?` so Claude Code reports its state through the terminal without hooks. Not
before the switch.

### Not planned

- **Image protocols (sixel, kitty graphics, iTerm2).** Claude Code does not use them for its
  output, alacritty_terminal does not parse them, and a pasted image already travels as a
  saved file path, bracketed-pasted into Claude Code so it shows `[Image #N]`
  (`terminal/paste.rs`). Revisit if a tool the user uses every day needs them.
- **Kitty keyboard protocol.** alacritty_terminal supports it behind `kitty_keyboard`, and
  Claude Code would then get Shift+Enter without `HANGAR_SHIFT_ENTER`. Turning it on changes
  every key a program receives in both clients, so it is a separate decision with its own
  tests, not part of this work.

## Must-have list for the switch

1. Links: OSC 8 cells, wrapped URLs, hover underline and tooltip, Ctrl+click, refused schemes
   (item 1).
2. `FORCE_HYPERLINK=1` in sessions and OSC 8 in the attach snapshot, together with item 1
   (item 1).
3. File paths open at the line, in the editor when it exists, else VS Code (item 2).
4. Search in the scrollback (item 3).
5. `/copy` through OSC 52 (item 4).
6. From `docs/client-bugs.md`: 10, 11, 12, 16, 18 and 23.

### Where each one stands (T33)

- **Links (1):** built. `crates/hangar-next/src/terminal/links.rs` decides what a word is
  (web address, `file://`, path at a line, refused scheme); `Screen::word_at` reads a word
  across wrapped rows and `Screen::hyperlink_at` groups OSC 8 cells by id. Holding Ctrl over a
  link underlines all of it and turns the pointer into a hand; after 500 ms a tooltip says
  "Ctrl+clic abre …". Ctrl+click opens it even when the program has the mouse; a plain click
  selects. The right-click menu adds "Abrir enlace" and "Copiar enlace" on a link. Any OSC 8
  scheme other than `http`, `https`, `mailto` and `file` is refused with a notice.
- **`FORCE_HYPERLINK` and the snapshot (2):** done in T33a.
- **Paths (3):** every form of item 2 is read. A path becomes a link only once a worker thread
  has seen it exist (`terminal::Exists`), so hovering never waits on the disk; a Ctrl+click on
  a path never hovered checks it then. Relative paths resolve against the folder the shell
  last named with OSC 7 (item 6), else the session's worktree. Opening goes through `terminal::open_path_at`, today
  VS Code with `--goto`; the in-window editor takes over by changing that one function.
  Ctrl+Shift+click opens the same way until the editor exists.
- **Search (4):** built. Ctrl+Shift+F while a terminal has the keyboard, or the leader then
  `/`; file search moved to the leader then `b`. The bar takes typing until Esc, searches
  100 ms after typing stops, starts on the newest match, Enter goes up, Shift+Enter down,
  "Aa" and ".*" toggle case and regular expressions, and the counter reads "3 de 17". Matches
  are drawn over the grid and marked on the scrollbar; while output streams they are searched
  again at most every 250 ms.
- **`/copy` (5):** done in T33a and T5c-1.
- **Bugs (6):** 10 and 12 were done before; 11, 14, 16 and 18 now have tests; 23 is built
  with iced's `advanced` feature (see `docs/client-bugs.md`).

### Where items 5 to 10 stand (T33b)

Each is tested in `crates/hangar-next/src/terminal/widget_tests.rs`, which drives the real
widget tree across frames, or in the unit tests of the module named.

- **Link picker (5):** done. Ctrl+Shift+J while a terminal has the keyboard, or the leader
  then `o` ("abrir un enlace"), labels every link on screen with `a`, `s`, `d` and so on (two
  letters past nine). Typing a label opens it, typing it with Shift copies it, Esc or any
  other key cancels. "No hay enlaces en pantalla" when there are none.
  `crates/hangar-next/src/terminal/keys.rs`.
- **Shell integration (6):** done for output the client reads. `hangar_core::terminal::shell`
  finds OSC 7 and OSC 133 before the parser and `Session::feed` records each against the line
  the cursor was on. Relative paths in links resolve against the folder OSC 7 named; Ctrl+Up
  and Ctrl+Down on the primary screen jump to the previous or next prompt; the scrollbar
  marks each command, red when it failed. Hangar adds the marks itself to the shell a session
  keeps (`hangar_core::shell_integration`, written by `shell_start` in
  `crates/hangar-core/src/pane.rs`): bash, Git Bash included, ends with
  `exec bash --rcfile <state>/start/<pane>.bashrc -i`, a file that sources `~/.bashrc` first
  and then appends to `PROMPT_COMMAND` and `PS0` (a theme that rebuilds `PS1` keeps its marks);
  PowerShell's start script wraps the `prompt` its profile defined and reports
  `$LASTEXITCODE`, or 1 for a failed cmdlet, with no output-start mark since PowerShell has no
  hook before a command. The agent runs before the hooks exist, so Claude Code's output is not
  touched. Hangar starts bash or PowerShell, never zsh; a zsh user who wants the marks pastes
  `hangar_core::shell_integration::ZSH` (a `precmd` and `preexec` pair) into `~/.zshrc`. The
  terminal's right-click menu adds "Seleccionar la salida" and "Copiar la salida" over a
  command that printed something: from its output's first line to the line before the next
  prompt. Once the scrollback is full (5,000 lines) the recorded lines drift by what scrolled
  off.
- **Claude Code turns (7):** done. Without prompt marks, Ctrl+Up and Ctrl+Down jump between
  rows that start with `> ` on a background of their own, Claude Code's user messages
  (`Screen::turns`). On the alternate screen the keys go to the program.
- **Text that reads right (8):** done. Underlines keep their style (`SGR 4:2` to `4:5`) and
  color (`SGR 58`); every color under 4.5 to 1 against its background is lightened or
  darkened the least that passes (`paint::readable`, tested on every ANSI color and its `DIM`
  in both themes); two characters JetBrains Mono would join are drawn as separate texts.
- **Repaint only what changed (9):** done. `Screen::update` rebuilds only the rows alacritty
  marks damaged and reuses their buffers; the grid is cached in bands of eight rows
  (`terminal_view::Grid`), so one changed row redraws one band; the cursor and the marks are
  drawn each frame over it. Output reaches the window at most once every 8 ms
  (`link::next_paced`), and the find bar searches streaming output on a worker, 500 rows per
  hold of the grid's lock. A touchpad part way through a row still redraws every band, since
  the rows are drawn shifted.
- **Visual bell (10):** done. A bell from a session whose terminal does not have the keyboard
  turns its tab and header amber for 400 ms. `OSC 7501` waits for a public specification.

## Decided questions

Both were left to the parent session on 2026-11-28 and decided as follows.

- The terminal search opens with both: Ctrl+Shift+F while a terminal has the keyboard, and
  the leader `Ctrl+.` then `/`. File search moves to the leader then `b`.
- Every kind of link, OSC 8 included, opens with Ctrl+click only, so a plain click always
  selects text.
