# Files, editor and diffs: reviewing agent work in Hangar

> The GTK window this document compares against was removed on 2026-12-02 (`docs/decisions.md`,
> "The GTK window is removed; hangar-next is the app"). What it says about that window is history.

Most of what the user does in Hangar is check what an agent changed: open the session, see which
files moved, read the diff, jump into a function to understand it, and decide whether to trust
it. Today he leaves Hangar for that, because the explorer, the editor and the diff views feel slow
or incomplete. A typical case: an agent edits `cart.service.ts` in an Angular worktree and creates
two new files. The tree does not show the new files until someone clicks "Volver a leer la carpeta
y git", the diff shows one file at a time with no line numbers and no colour for the code, and
Ctrl+click on `CartItem` opens a text search instead of the interface, because two files declare
something with that name.

This document records what makes the current views slow or incomplete (with file and line), what
VS Code, GitHub, T3 Code and Zed do better, the experience we are building, ordered by how much it
helps review, and how the work splits between GTK-free crates, the daemon and the two clients.
Every item of `docs/client-parity.md` under File explorer, Editor, Diffs commits and branch, and
Search stays; the last section maps each one.

## What is slow or missing today

| Problem | Evidence | What the user sees |
| --- | --- | --- |
| The tree is rebuilt from scratch on every expand, collapse and folder read | `src/explorer.rs:270` removes every row and recreates it; called from the click handler (`:427`) and from every directory read that lands (`:308`). Each row is a `GtkButton` with a box, an arrow, an icon, a label and a mark (`:359`) | Clicking a folder in a big tree stutters; a refresh with ten folders open rebuilds the whole tree ten times |
| The tree is not virtualized | `tree` is a plain `gtk::Box` of buttons (`src/explorer.rs:48`), not a `ListView` | Opening a folder with 2000 files creates about 12000 widgets |
| Nothing watches the disk | The tree and its git marks refresh only on the button or on switching sessions (`src/explorer.rs:223`, `src/app.rs:1374`, `:1659`, `:3691`) | New files from the agent do not appear; `M` marks go stale |
| A refresh throws away every folder read | `reload` clears the folder cache (`src/explorer.rs:226`) | Every refresh re-reads every open folder |
| Quick open sees at most 20000 files, picked by walk order, and ignores `.gitignore` | `files::walk(&root, 20_000)` (`src/explorer.rs:258`); a fixed skip list instead of git's rules (`crates/hangar-core/src/files.rs:6`) | In an Angular repo, `.angular/cache` and `coverage/` fill the list; in a monorepo, files past the cap never appear |
| Go to definition matches names, not code | A line scan of definitions by name (`crates/hangar-core/src/symbols.rs`); two matches open a text search (`src/app.rs:2561`) | Ctrl+click on a common name (`Item`, `Props`, `new`) lands in search, not on the definition |
| The symbol index never refreshes | Built once per worktree switch (`src/app.rs:2638`, called from `:1375`, `:1660`) | A function the agent just wrote cannot be jumped to |
| No references, rename, outline, breadcrumbs, peek or back | None of these exist in `src/editor.rs` or `src/app.rs` | "Who calls this?" means leaving Hangar |
| A diff shows one file at a time, unified only | `show_patch` loads the selected file only (`src/diffview.rs:351`) | Reviewing 12 files is 12 clicks with no overview |
| The diff has no line numbers and no code colours | The patch view turns line numbers off and uses the `diff` language, which colours `+` and `-` but not the code (`src/editor.rs:661`, `:670`) | Hard to tell what a changed line is, or say "line 42" |
| No word marks inside a changed line | Fills are per line (`src/editor.rs:639`) | A one-character change in a long line has to be found by eye |
| No "viewed" marks and no "what this session changed" | Bases are uncommitted, a commit, or the branch (`src/app.rs:1741`, `:1778`, `:1820`) | No way to know which files were already reviewed, or to see only the agent's work since the session started |
| A new file's diff has no line numbers | Untracked files are rendered with a made-up header and no hunk header (`crates/hangar-core/src/vcs.rs:278`) | |
| `git diff` runs without `--no-ext-diff` | `crates/hangar-core/src/vcs.rs:238` | With `diff.external` set in the user's git config, the patch is the external tool's output |

The editor itself is in better shape: files load off the main thread (`src/editor.rs:244`),
highlighting turns off above 512 KB (`:13`), and search runs ripgrep off the main thread with a
debounce (`src/searchview.rs:198`). Search needs nothing from this work.

### Measurements

On a scratch repository built for this (500 folders of 100 TypeScript files, 50000 files in all,
plus a 10000-file `.angular/cache` folder that `.gitignore` excludes, and one 5000-line file with
1500 lines changed, so its diff has 3000 changed lines), on this Windows machine:

| Step | Today | With `hangar-files` |
| --- | --- | --- |
| List files for quick open | 26 ms, but stops at 20000 of the 60003 files on disk, and the 10000 ignored ones count toward the cap | 161 ms for all 50003 files git keeps, none ignored |
| First query in quick open, then each keystroke | not measured (same matcher) | 39 ms, then 1 ms |
| Git marks (`git status`) | 49 ms | 49 ms, the same call |
| Pick up one new file the agent wrote | a manual refresh that re-reads every open folder | 68 ms for that one path |
| Read every folder and flatten the open tree into rows | not measurable outside GTK; each click rebuilds every row widget | 67 ms to read, 32 ms to flatten 60615 rows, of which a virtualized list draws only those on screen |
| Load the review: two files, 3001 changed lines, with line numbers and word marks | today's patch for one file is a `git diff` call (235 ms from a shell) plus a tag per line on the main thread | 141 ms for both files, on a worker thread; the parse with word marks is 3 ms of it |
| Read the 5000-line, 310 KB file | under 1 ms | unchanged |

The numbers say the slowness is not in reading the disk or git: both are fast enough. It is in
what happens on the main thread and in what never happens: whole-tree widget rebuilds on every
click, a diff fed to the text view one file at a time, and no refresh unless asked. The engine
below moves the work off the drawing thread and makes the views update by themselves.

The first version of `FileIndex::scan` asked `git ls-files --deleted` for deleted files and took
1636 ms on this repository; `git diff --name-only --diff-filter=D` answers the same in about 70 ms
because it trusts the file times git already cached, and is what the crate uses.

## What the reference tools do

- **GitHub's "Files changed"** puts a tree of changed files beside the diff, with a filter (`t`
  focuses it). Each file has a "Viewed" checkbox that folds it and counts toward a progress bar,
  and "if the file changes after you view the file, it will be unmarked as viewed". Split and
  unified layouts switch from one setting.
  ([reviewing changes](https://docs.github.com/en/pull-requests/collaborating-with-pull-requests/reviewing-changes-in-pull-requests/reviewing-proposed-changes-in-a-pull-request),
  [filtering files](https://docs.github.com/en/pull-requests/collaborating-with-pull-requests/reviewing-changes-in-pull-requests/filtering-files-in-a-pull-request),
  [shortcuts](https://docs.github.com/en/get-started/accessibility/keyboard-shortcuts))
- **T3 Code**, a GUI that runs Claude Code and Codex threads each in its own worktree, has a diff
  panel with a "Working tree" scope and a "Branch" scope, split or unified layout, word-level
  highlights and virtualized rendering through the `@pierre/diffs` library. It had to ignore
  `diff.external`, because an external diff tool breaks patch parsing.
  ([repository](https://github.com/pingdotgg/t3code), [PR 4854](https://github.com/pingdotgg/t3code/pull/4854),
  [diffs.com](https://diffs.com/)) A third-party summary says it snapshots each agent turn with git
  to show per-turn diffs ([DeepWiki](https://deepwiki.com/pingdotgg/t3code/5.4.2-checkpoint-system)).
- **VS Code** answers navigation through language servers: F12 go to definition, Alt+F12 peek
  definition, Shift+F12 find all references, F2 rename across files, Ctrl+Shift+O symbols of the
  file, Ctrl+T symbols of the workspace, Alt+Left and Alt+Right to go back and forward, and
  breadcrumbs with the symbol path under the cursor
  ([editing evolved](https://code.visualstudio.com/docs/editor/editingevolved)). Its explorer
  merges single-child folders ("compact folders"), and its diff editor switches between inline and
  side by side and folds unchanged regions
  ([diff editor](https://code.visualstudio.com/docs/sourcecontrol/staging-commits)).
- **Zed** is fast because it draws with the GPU in a few instanced primitives
  ([blog](https://zed.dev/blog/videogame)), keeps text in a tree with summaries so line and
  UTF-16 conversions are logarithmic ([blog](https://zed.dev/blog/zed-decoded-rope-sumtree)), scans
  worktrees on background threads with git's ignore rules, and shows references, diagnostics and
  search results as excerpts of many files in one view, its "multibuffer"
  ([docs](https://zed.dev/docs/multibuffers)).
- **The Language Server Protocol** is the standard those editors share: JSON messages framed by a
  `Content-Length` header over the server's standard input and output, an `initialize`
  handshake, and requests such as `textDocument/definition`
  ([specification 3.17](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/)).
  `typescript-language-server --stdio` wraps TypeScript's own `tsserver`
  ([repository](https://github.com/typescript-language-server/typescript-language-server));
  `rust-analyzer` runs `cargo metadata` and a `cargo check` when it starts, and can use gigabytes
  on a large workspace ([book](https://rust-analyzer.github.io/book/other_editors.html),
  [discussion](https://github.com/rust-lang/rust-analyzer/discussions/20871)). That startup cost
  is why servers belong in the daemon, not in a window.

## The experience we are building, by payoff for reviewing agent work

### 1. Review what the session changed

A "Revisión" view, the first thing to open after an agent finishes. On the left, the changed
files as a folder tree with single-folder chains merged (`src/app/core`), each with its `A`, `M`,
`D` or `R` mark, its `+12 −3` counts and a "Visto" checkbox; above it, "4 / 12 vistos" and a
filter box. On the right, every file's diff one after the other in a single scrolling view, the
way GitHub shows a pull request, each with line numbers on both sides, the code coloured by its
language, the changed words marked inside each changed line, and unchanged stretches folded as
"42 líneas sin cambios" that open on click. A viewed file folds; a file the agent changes again
after it was viewed unfolds and loses its mark, so the mark means "I read this exact version".

The base is chosen at the top: "Esta sesión" (the working tree against the commit the session
started from: everything the agent did, committed or not), "Sin commitear" (today's "Cambios"),
"Rama" (today's "Rama") and one commit (today's "Commits" list opens it here). Files over 3000
changed lines and untracked files over 1 MB load folded and open on request, so one generated
file never stalls the view.

| Key | Action |
| --- | --- |
| Ctrl+Shift+G | Open "Revisión" for the active session, the key VS Code gives its source control view (Ctrl+Shift+D, K and L keep opening today's views) |
| `n` / `p` | Next or previous change, crossing files |
| Alt+Down / Alt+Up | Next or previous file |
| `v` | Mark the file viewed, fold it and move to the next unviewed one |
| `s` | Side by side or inline, remembered |
| `e` | Unfold the folded lines under the cursor |
| `t` | Focus the file filter, as on GitHub |
| Enter | Open the file in an editor tab at that line |

### 2. Go to definition, references and rename through language servers

F12 and Ctrl+click keep their meaning, answered by the language server of the file's language,
which knows imports, types and scopes: `CartItem` lands on the interface it refers to, in
whatever file. Added on top:

| Key | Action |
| --- | --- |
| Alt+F12 | Peek the definition in a box under the line, without leaving the file |
| Shift+F12 | Every reference, as a list grouped by file with the line around each, in the "Buscar" pane's layout |
| F2 | Rename the symbol across files, showing the files and lines that change before applying |
| Ctrl+F12 | Go to the implementation of an interface or trait |
| Alt+Left / Alt+Right | Back and forward through jumps, across files (only while an editor has focus, since the terminal uses them to move by word) |

Hover keeps its card ("Ctrl+click para ir · F12 desde el cursor") with the server's type and
documentation. Servers are found on `PATH`; when one is missing, the status bar says which and how
to get it ("TypeScript: sin servidor · npm install -g typescript-language-server typescript@6"), and
the current name index answers as it does today, so nothing that works now stops working.

Angular templates (`.html` files with Angular syntax) need Angular's own server, which needs the
project's TypeScript and Angular paths; it is a follow-up once TypeScript files work.

### 3. Quick open over every file

F1 and Ctrl+Shift+O keep "Abrir archivo". The list comes from git's index of the worktree, so it
has every file git keeps or would keep and nothing it ignores, with no 20000 cap, and it updates
as files appear. Recently opened files come first. Typed prefixes switch what is listed, as in VS
Code: `@` the symbols of the current file, `#` symbols of the whole workspace, `:` a line number.

### 4. Breadcrumbs and outline

Above the editor, the path and the symbol path under the cursor: `src › app › cart.service.ts ›
CartService › total`. Each part opens a list of its siblings. Ctrl+Shift+. focuses it. The same
symbols, as a tree, fill an "Esquema" list that can sit under the file tree.

### 5. A tree that keeps up

The explorer becomes a virtualized list, so only the rows on screen exist as widgets, whatever
the worktree's size. A file-system watcher updates it within about 150 ms of an agent writing a
file, and git marks with it. Single-child folders merge into one row, files git ignores show
greyed instead of hidden, and the tree keeps every current button, menu entry and dialog.
LazyVim-style keys work while the tree has focus, as in neo-tree: `j`/`k` move, `l` or Enter
opens, `h` closes the folder, `a` new file, `A` new folder, `r` rename, `d` delete with the
existing confirmation, `y` copy the relative path, `/` filter.

### 6. Smaller editor additions

- A gutter mark on lines changed since the base, clicking it shows that hunk inline.
- "Línea de tiempo" for a file: the commits that touched it, each opening its diff.
- Multiple cursors (Ctrl+D next occurrence, Alt+click) in the new client; GtkSourceView has no
  multiple cursors, so the GTK client goes without.

## Architecture

```text
             ┌──────────────────── hangard (daemon) ─────────────────────┐
             │ per worktree: FileIndex + Watcher (hangar-files)          │
             │ per worktree and language: language server (hangar-lsp)   │
             │ per session: start commit, Viewed store                   │
             └───────────▲───────────────────────────────▲───────────────┘
                         │ hangar-proto                  │
              ┌──────────┴─────────┐          ┌──────────┴─────────┐
              │ GTK client         │          │ hangar-next (GPU)  │
              │ Tree, diff rows    │          │ Tree, diff rows    │
              └────────────────────┘          └────────────────────┘
```

Two crates hold the logic, with no GTK and no async runtime, so both clients and the daemon use
the same code and it is unit tested:

- **`crates/hangar-files`**: `FileIndex` (the worktree's files from `git ls-files`, refreshed per
  event batch, fuzzy query with recent files first through the matcher `Ctrl+K` already uses),
  `Tree` (the explorer as a flat list of visible rows with compact folders, git marks and ignored
  flags; it says which folders it needs read and does no I/O itself), `watch` (file-system events
  in batches, with build-folder noise and `.git` internals filtered out), `review` (changed files
  against a base, untracked files included, large files folded, `Viewed` marks keyed by a
  fingerprint of the file's diff) and `diff` (hunks with both line numbers, word marks and
  side-by-side rows).
- **`crates/hangar-lsp`**: the protocol framing, a `Client` per server process (one reader
  thread, blocking requests with timeouts, cancel on timeout, answers to the server's own
  configuration requests), discovery on `PATH` with an install hint when a server is missing, and
  `Servers`, the pool with one server per worktree and kind.

The daemon owns what is costly to start or must survive a window: language servers (a
rust-analyzer index can take a minute and gigabytes), the watchers, the file index, the commit
each session started from, and the viewed marks, stored next to the other state files under
`~/.local/state/hangar/`. A client keeps only what it draws: the tree's expanded folders (already
saved in `config.json`) and the rows on screen. Until the daemon protocol carries these requests,
the GTK client can call both crates in-process from `gio::spawn_blocking`, which is how it calls
`hangar-core` today.

The daemon side is wired (`hangard/src/code.rs`): `ClientMessage::Code` carries quick open, tree
rows, file reads, a wait for changes on disk, the review with viewed marks, and definition,
implementation, references, hover, outline and rename, documented for client authors in
`crates/hangar-proto/src/code.rs`; `hangar_client::Client::code` sends one and returns a channel
with its answer. Decisions taken while wiring it:

- **A rename returns edits; the client applies them.** Only the client knows which files are
  open with unsaved changes, so it edits those buffers in place and writes the others. The
  edits come with byte columns, so `hangar_lsp::types::apply_edits` with `Encoding::Utf8`
  applies them.
- **The start commit** of a session is `HEAD` the first time the daemon starts it, kept in
  `<state>/review/starts.json`; before that, "Esta sesión" uses the merge-base with the default
  branch and says so (`from: branch-base`). That answers the first open question below.
- **Viewed marks** are kept per session and base in `<state>/review/<session>/<base>.json`, and
  fingerprint the file as the review list shows it, so a file too large to list in full keeps
  its mark when it is opened alone.
- **Language servers start on first use**, per folder and kind, and stop after 15 minutes
  without a request or with the folder's last session; file-system events reach them as
  `workspace/didChangeWatchedFiles`, so a function the agent just wrote can be jumped to.
- **TypeScript needs `typescript@6`.** TypeScript 7 is the native compiler and ships no
  `tsserver`, which `typescript-language-server` wraps; the install hint names version 6.

## The new client's editor and review: `crates/hangar-editor`

hangar-next does not use GtkSourceView, so its editor and its review are our own library crate,
drawn on an iced canvas the way the terminal is (`crates/hangar-next/src/terminal_view.rs`).
hangar-next embeds it in each session's code view (`crates/hangar-next/src/ide/`), and the demo
window (`examples/demo.rs`) still runs it alone for screenshots and timing.

- **Text** lives in a `ropey` rope (`buffer.rs`), so an edit or a line lookup costs the same on a
  100k-line file as on a short one. Undo groups a run of typed letters into one step and starts
  a new step after a pause of one second, a cursor jump, a space after a word, or a paste.
- **Colours** come from tree-sitter (`highlight.rs`) on a worker thread: an edit re-parses only
  around itself, and the colour query runs over the lines on screen plus 150 on each side. The
  colours are the terminal palette of `brand/tokens.toml` as `DESIGN.md` assigns them. Rust,
  TypeScript, TSX, JavaScript, JSON, HTML, CSS (SCSS reads with the CSS grammar), Markdown,
  YAML, TOML, Python and shell are coloured.
- **Drawing** lays out and draws only the rows on screen (`layout.rs`, `view.rs`), with folds by
  indentation, soft wrap (Alt+Z), visible whitespace and the minimap as switches, line numbers,
  the current line, the 100-column margin, bracket pairs, find marks and diagnostics.
- **Keys** are VS Code's defaults (`keymap.rs`): Ctrl+D and Ctrl+Shift+L, Alt+click and
  Ctrl+Alt+Up/Down for more cursors, Alt+Up/Down to move lines, Ctrl+/ to comment, Ctrl+] and
  Ctrl+[ to indent, Ctrl+Shift+[ and ] to fold, Ctrl+K Ctrl+0 to fold all, Ctrl+F and Ctrl+H with
  case, whole word and expression switches, Ctrl+G to go to a line, Ctrl+S to save.
- **Language features** go through the `LanguageHost` trait (`glue.rs`), which hangar-next
  implements over `hangar_proto::code`: F12 and Ctrl+click, Alt+F12 opens the definition in a
  panel under the line, Ctrl+F12 and Shift+F12 list implementations and references grouped by
  file, F2 renames (this buffer is edited in place, the other files come back to the host),
  Ctrl+Shift+O lists the file's symbols, Ctrl+K Ctrl+I shows the hover card. Every jump reports
  where it came from, so the host keeps one Alt+Left/Alt+Right history across files.
- **Disk**: a file over 64 MB or with a NUL byte in its first 8000 bytes does not open; over
  8 MB it opens without colours. Saving checks the file's size and time against what was read:
  when someone else wrote it, the first Ctrl+S shows "El archivo cambió en disco y tenés cambios
  sin guardar. Guardar los pisa." and the second one writes. `\r\n` files are saved with `\r\n`.
- **The review** (`diff.rs`, `diff_view.rs`) draws every file of a `hangar_files` review on one
  canvas: side by side or inline (`s`), code coloured on both sides, the changed words marked,
  both line numbers, unchanged stretches folded as "N líneas sin cambios" that open on click or
  Enter, the current file's header pinned at the top with its "Visto" box, and notices for
  binary files, renames with no change, mode changes and files too large to list. The tree on
  the left has "N / M vistos", a progress bar and a filter (`t`). Keys: `n`/`p` hunks,
  Alt+Down/Up files, `v` viewed, `e` open every fold of the file, Enter or a double click opens
  the line in an editor.

Measured with the demo's `bench` scene on this Windows machine, on a generated 100k-line Rust
file of 6.7 MB, release build, while other agents were building: opening it (read and rope)
took 9.5 ms; the first colours of the screen, which need a full parse on the worker, 984 ms;
laying out one screen 34 µs; scrolling a page 17 µs; typing one character at line 50001 took
150 µs on the UI thread, with the re-coloured line back from the worker 34 ms later.

## The code view in hangar-next: `crates/hangar-next/src/ide/`

Each session gets one code view, made the first time it is opened (Ctrl+Shift+B, the header's
`▤`, or the actions of Ctrl+Shift+D, L, K and F) and kept while its pane shows the terminal again,
so switching back is instant. It shows in the session's pane in place of the terminal.

- **The explorer** asks the daemon for its rows (`CodeRequest::Rows` with the open folders) and
  keeps one `Watch` request waiting at all times, so an agent's write reloads the tree, reloads
  clean editors and reads open reviews again. neo-tree's keys work while it has the focus.
- **Editor tabs** are `hangar_editor::Editor`s. The language features go through `DaemonHost`
  (`ide/host.rs`), which turns each `LanguageHost` call into a `Code` request and its answer
  into the editor's types on a thread, so a slow server never holds a key. A jump to another
  file opens it, and one history serves Alt+Left and Alt+Right across files. A rename edits open
  files in place and writes the others on a thread.
- **Quick open and the palette** are one box, as in VS Code (`ide/palette.rs`): Ctrl+P lists the
  daemon's file index with recently opened files first, `>` (or F1) lists commands, `:` a line,
  `@` the file's symbols.
- **Search in the folder** runs `hangar_core::search` (ripgrep or `git grep`) on a thread for
  each change of the text or the switches, and drops answers to older searches.
- **"Revisión"** is a tab per base (this session, uncommitted, the branch, one commit) drawn by
  `hangar_editor::diff_view`; its "Visto" marks come from and go to the daemon (`SetViewed`).
  The commits list reads `git log` on a thread; a commit opens its own review tab.
- **Keys**: the view's own (Ctrl+P, F1, Ctrl+Shift+P, Ctrl+Shift+F, Ctrl+Shift+E, Ctrl+Shift+G,
  Ctrl+W, Ctrl+Tab, Ctrl+`) are none the editor binds, so they win wherever the focus is; every
  other key goes to the editor, and a key nobody takes never reaches the terminal behind.
  Ctrl+Shift+O is the editor's outline, as in VS Code, so quick open moved from GTK's F1 and
  Ctrl+Shift+O to Ctrl+P, and F1 is the palette.

## Parity: where each current feature lives

| Today (`docs/client-parity.md`) | In the new design |
| --- | --- |
| Tree toggle, header buttons, "Sin sesión" | Same buttons over the virtualized `Tree` rows |
| Icons and git marks rolled up into folders | `Row::change` (same `change_marks`), icons unchanged |
| Expanded folders saved in the config | `Tree::set_expanded` and `Tree::expanded` |
| Inline new file, folder and rename; right-click menu; delete confirmation; error dialog | Unchanged widgets on top of the new rows |
| Opening a file expands the tree down to it | `Tree::reveal` |
| Editor, colours, line numbers, undo, status bar, save, find and replace, reload on disk change | Unchanged |
| F1 / Ctrl+Shift+O "Abrir archivo" | `FileIndex::query`, every file, recent first |
| F12 / Ctrl+click definition, hover card | Language server first, the current name index when none is installed |
| Symbol index for six languages | Kept as the fallback |
| "Cambios", "Commits", "Rama", "Solo el diff" / "Archivo completo", "Volver a leer", "Nada cambió todavía", colours, double-click opens, "Ver cambios" | Kept as views; each base also opens in "Revisión"; "Archivo completo" becomes unfolding every gap |
| Search tab, toggles, glob, scope, "Mostrar N resultados más", ripgrep or `git grep` | Unchanged |

## Open questions

- Whether "Revisión" replaces "Cambios" as Ctrl+Shift+D once it is proven, or stays beside it.
