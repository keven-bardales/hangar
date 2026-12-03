# How much room the code view leaves for the text

The code view of hangar-next (`crates/hangar-next/src/ide`) draws the explorer, the tabs and
the editor inside a session's pane. The user asked for the editor to give the text more room
("o en el modo editor tambien mejoremos esas funcionalidades de alguna forma"). This page
records how many pixels the chrome takes at a 1280 by 800 window, before and after the change
of 2026-11-28.

The numbers are computed from the widgets' paddings and font sizes in `ide/view.rs`, with
IBM Plex Sans at 13 px and iced's default line height of 1.3, not read off a screenshot:

- A flat button is 13 × 1.3 + 2 × 4 padding = about 25 px tall.
- A tab is the same button, plus the 2 px horizontal scrollbar of the strip: about 27 px.

## Above the text

| Row                                   | Before   | After    |
| ------------------------------------- | -------- | -------- |
| Bar ("Código", panels, Ctrl+P, F1)    | 31 px    | gone     |
| Rule under the bar                    | 1 px     | gone     |
| Tabs                                  | 27 px    | 27 px    |
| Total                                 | 59 px    | 27 px    |

The tabs, the open file's path (the breadcrumb, `src › app › cart.ts`) and the panel
buttons ("Archivos", "Buscar", "Commits", "Revisión", the way back to the terminal) now share
one row. "Ir al archivo" (Ctrl+P) and "Comandos" (F1) left the bar: both are in the palette
and in the empty view's hints. At 800 px of window height that gives back 32 px, about two
lines of code.

## Beside the text

| Piece          | Before                 | After                                         |
| -------------- | ---------------------- | --------------------------------------------- |
| Side panel     | 290 px, fixed          | 290 px at first; dragged from 160 to 640 px, kept in `code-view.json`; Ctrl+B hides it (0 px) and brings the same panel back |
| Its edge       | 1 px rule              | 5 px handle with a 1 px rule, for dragging    |
| Minimap        | always on              | on only when the window is at least 1100 px wide |

At 1280 px the window keeps the minimap; under 1100 px each file opens without it, and
"Minimapa" in the palette turns it back on.

## Reviews and commits are tabs of the pane

Since 2026-11-28 the code view's own strip holds only the open files. Each review ("Revisión ·
Sin commitear", "Rama", "Preparados", a commit) and the commits list are tabs of the pane's
strip, beside "Terminal", "Conversación" and "Código", and each shows on its own page with
no side panel, so a review gets the whole width of its pane. The bar's "Commits" opens the
commits page instead of a side panel. In a pane under 560 px wide the bar's buttons are glyphs
(`▤` `⌕` `◷` `±` `←`), the breadcrumb goes, and the side panel and the editor take turns.

