# Interface notes

How the window (`crates/hangar-next`) looks and how to check it. Read this before changing
anything visual.

## Look at the window before you believe it

A compile, a test or a clippy run will not tell you a view draws wrong; a picture will. There
are three ways to get one.

**A window of its own.** `hangar-next --screenshot <png> <seconds>` opens the window, waits the
given seconds, saves a picture and closes. To keep the user's sessions out of it, start a
`hangard --profile <dir>` on scratch data and pass the same `--profile`. `--open <n>` opens the
n-th card first and `--view <what>` opens a dialog, a menu or a mode before the picture;
`hangar-next --help` lists them.

```bash
cargo build --release -p hangard -p hangar-next
./target/release/hangard --profile /tmp/shot &
./target/release/hangar-next --profile /tmp/shot --open 1 --view chat --screenshot /tmp/chat.png 8
```

**The running window.** `--screenshot` opens a window of its own, which steals the keyboard from
whatever the user is typing into. A window that is already running answers `hangar shot
[file.png]` instead, through the daemon, and the command prints the path of the PNG. That path,
named in an answer, is drawn in the conversation pane, so an agent can show what it changed.
Several of them in one message are one gallery.

**The headless tests.** The window's tests drive the real view through iced's simulator
(`app/ui_tests*.rs`). `HANGAR_SNAPSHOTS=<folder> cargo test -p hangar-next
snapshots_of_each_view -- --ignored` writes pictures of each view at several pane widths.

## Icons and controls

The GPU window (`crates/hangar-next`) draws every icon of its own from Lucide, the line icon set
T3 Code uses, so the toolbar, the sidebar and the composer share one stroke and one color.
The icons come as a font: `crates/hangar-next/assets/fonts/Lucide.ttf` is `lucide-static` 0.564's font cut to the
icons in `crates/hangar-next/src/icons.rs` (57 of them, 19 KB), with its ISC license in `Lucide-ISC.txt`. An icon
is a text in that font, so it takes its button's color, and a test clicks it by
`Icon::X.glyph()`. To add an icon, add its codepoint from lucide-static's `font/info.json` to
the list, cut the font again with fontTools (`pyftsubset lucide.ttf --unicodes=...`), and add
the variant; `icons::tests` fails when a variant's character is missing from the font.

Icons are 16 px in `text.secondary`, the accent while their toggle is on (`controls::ghost_on`),
14 px beside small text and 12 px for disclosure chevrons. Emoji a person or an agent writes
(messages, titles, a project's emoji icon) stay emoji; status dots stay drawn circles.

`crates/hangar-next/src/controls.rs` holds every control's style, after T3's shadcn components:

| Control                     | Height | Look                                                             |
| --------------------------- | ------ | ---------------------------------------------------------------- |
| Primary button              | 32 px  | Accent fill, `accent.on` text, lighter on hover                  |
| Secondary button            | 28/32  | `bg.elevated` with a 1 px `border.default`                       |
| Ghost button, icon button   | 28 px  | No fill until hovered (`bg.hover`); icon buttons are square      |
| Chip that toggles a filter  | 28 px  | 1 px border; the accent's soft fill and border when on           |
| Text field, composer box    | 32 px  | 1 px border, `border.strong` on hover, the accent when focused, `text.tertiary` placeholder |
| Menu row                    | 28 px  | No fill until hovered, `bg.selected` while the keyboard is on it |
| Picker                      | 28 px  | A secondary button with its chevron; its list is a menu panel   |

Buttons, fields, chips and panels share an 8 px corner (`controls::RADIUS`); rows inside a menu
use 6 px. `controls::labelled` centers a label on the button's middle; the composer's "Enviar"
uses it with Lucide's arrow, and `ui_tests_controls` checks the label and the arrow sit within
1 px of the button's middle.

## Colours live in one file

Every colour, radius and size the window draws comes from `crates/hangar-next/brand/tokens.toml`,
read once at start by `tokens.rs`; `brand/DESIGN.md` says what each value is for. Never write a
colour literal in a view: add the token, or use one that exists.

## A status light has to be readable at a glance

- **Shape as well as colour.** `●` working, `◉` needs you, `○` done, `⏸` paused. Colour alone
  asks the reader to tell green from amber in a 10 px dot at the edge of their vision.
- **Never let the state blink.** A state derived from a measurement needs hysteresis, or it
  oscillates around the threshold and becomes noise. Leaving a state is slower than entering
  it; see the decision on this in `decisions.md`. A steady animation is not that: it always
  means the same state. *Te necesita* pulses, *trabajando* breathes, and the two states that
  are not about to change sit still.

## Text

Interface text is Spanish; identifiers, comments and this page are English. Keep labels short
enough that the sidebar does not need to be widened: the sidebar opens at 370 px, which is the
real budget for every string in it.

Sizes, weights and line heights come from `typography.rs` (`ty::SMALL`, `ty::UI_STRONG`,
`ty::READ_LINE`), never a literal; JetBrains Mono is only for code, paths and terminals,
everything else is Inter. [typography.md](typography.md) has the scale and where it comes from.

## Before calling a visual change done

1. `cargo fmt --check`, clippy with zero warnings, tests, release build.
2. Take a picture and look at it.

## Each view fits the pane it is drawn in

Two panes side by side can make a view 420 px wide in a 1440 px window, so a view
reads the width of its own pane (iced's `responsive`), never the window's, and changes its
layout at fixed widths instead of squeezing the same layout:

| View            | Under 560 px (compact)                                         | 560 to 900 px (medium)         | 900 px and more (wide)        |
| --------------- | -------------------------------------------------------------- | ------------------------------ | ----------------------------- |
| Session header  | state and project only; the menus and the Chat \| Terminal switch folded into the "more" icon (Lucide `ellipsis`), which opens them on a second row | branch, no folder        | branch and folder |
| Tab strip       | view tabs show their glyph, the one on screen its title too; the strip scrolls sideways | full titles, scrolls when full | full titles          |
| Code view       | the side panel or the editor, whichever has the focus; bar buttons as glyphs; no breadcrumb | breadcrumb keeps the file and its folder | everything        |
| Review          | no tree of changed files; no "desde…" words or "Volver a leer"; no "Lado a lado" switch or title | tree and toolbar               | tree and toolbar              |
| Diff            | drawn in line while the diff itself is under 640 px (the choice of "Lado a lado" comes back when it is wide again) | same | side by side when chosen |
| Conversation    | the reading column fills the pane and the rails go (`chat/side.rs` `columns`); the composer's box gets its own line above the buttons | rails only when they fit | reading column at its widest, rails beside it |
| Terminal        | the grid follows the pane; only the header changes             | same                           | same                          |

The title is said once, in the session's tab; the header under it starts with the state and
"project /", and a conversation's chips and buttons share that row. The top right pane's strip
also carries the Ctrl+K box, the bell and the lid switch, so a conversation has two rows above
its first message; `docs/decisions.md` has why.

The session's buttons wait in the header's menus (`app/header_menu.rs`): "Código" (tree,
changes, commits, the branch, search in files, VS Code and the folder), "Vista" (split or pin,
focus mode, artifacts, the session's browser) and, in a conversation, "Conversación" (previous
and next message, fold all, media, rails, subagents). Each opens as a popover under its button
and names every action with its shortcut. The conversation's search is Ctrl+F and its end is
End or the "Ir al final" pill, so neither has a header button.

Before the menus, the pull request icon (Lucide `git-pull-request`) with a count opens "Pull
requests de esta tarea" (`app/task_prs.rs`, logic in `hangar-core/src/task_prs.rs`): the pull
request of the session's branch, the ones its conversation names or `hangar link` attached,
and the same from the other tabs of its worktree and from every session whose title or branch
names one of its ticket keys, so a ticket split over two repositories shows as one list. Each
row says its state, number, title, repository, where it came from, its checks and its review;
a click opens it in the browser, and "Ver cambios" opens its branch's whole diff in the code
view of the session that has it checked out. Open ones come first.

The widths are constants beside the code that uses them: `COMPACT_WIDTH` and `MEDIUM_WIDTH` in
`app/panes.rs` and `ide/view.rs`, `TREE_MIN_WIDTH` in `hangar-editor/src/diff_view.rs`,
`SPLIT_MIN_WIDTH` in `hangar-editor/src/diff.rs`. Pictures of the terminal, the conversation,
the code view and a diff at pane widths of 420, 700 and 1200 px come from
`HANGAR_SNAPSHOTS=<folder> cargo test -p hangar-next snapshots_of_each_view -- --ignored`, in
`<folder>/widths`.
