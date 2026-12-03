# Roadmap

Known gaps, roughly in the order they matter to daily use.

## Keep agents alive when the window closes

Done: `hangard` owns every terminal, so closing or crashing the window ends no session
([daemon.md](daemon.md)).

## Keep the window out of the way of the agents

Done, and listed here only because the rest of this page assumes it: the status hooks are
installed in both profiles, `hangar` and `hangar-session-name` are on the PATH, and
`wl-clipboard` is installed.

## Smaller features

- Search inside a terminal.
- Split a pane.
- Pin a session, and parent worktrees, both of which Orca's menu has. hangar-next pins a
  session to the top ("Fijar arriba", `config.pinned`); parent worktrees are still open.
- A filter by pull request state. Done ("Pull request" in Opciones, kept with a saved view).
- Reorder saved views. Done (`↑` and `↓` in Opciones).

## After the workbench

Done in this round: tabs over the main area, several terminals, one editor per file, the
tree with icons and a full context menu, inline naming, search across the worktree, the
commit list, the branch diff, the two diff widths, and Ctrl+click to a definition.

Still open, in the order they are worth doing:

- **A real language server.** `symbols.rs` finds where a name is defined by reading the
  files. It cannot tell two `handle` functions apart, find references, or rename. An LSP
  client would, at the cost of a server process per language per worktree.
- ~~**Staging from the diff.**~~ Done in hangar-next's code view: each hunk header of the
  "Sin commitear" review has "Preparar este bloque" (or the `a` key on the hunk), and the
  new "Preparados" review (the index against `HEAD`) has "Quitar de preparados". Both build
  the hunk's patch from git's own diff and run `git apply --cached` (`--reverse` to unstage)
  off the window's thread (`hangar_files::stage`); git's error shows in the view's notice.
  Staging measures the hunk against `HEAD`, so a file with other changes already staged is
  refused by git. Committing from the view is still open.
- **A minimap** and **go to line**.
- **Dragging a tab** to reorder it, and splitting the main area in two.
- ~~**Replace across files**~~, done in hangar-next's search panel: "Reemplazar…" opens a
  replace box, each hit previews its line with the match struck and the replacement shown,
  "Reemplazar" changes that line and "Reemplazar todo" every match in the listed files. The
  case, word and regex switches apply, and `$1` expands a group. Files open in a tab change
  in their buffer and wait for Ctrl+S; the rest are written on a worker thread, and a line
  that changed since the search is left alone and named in the notice.
