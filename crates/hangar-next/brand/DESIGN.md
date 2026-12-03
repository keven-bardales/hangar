# Hangar brand and design tokens

This document defines how the GPU client of Hangar (`crates/hangar-next`) looks. Hangar is a
desktop app where a developer runs many Claude Code agents side by side, and the window has to
answer one question at a glance: which agent needs me now. Every choice below is made for that
reader, who keeps the window open all day next to an editor.

The machine-readable copy of every value is `tokens.toml` in this folder. When the two disagree,
`tokens.toml` wins and this file is the bug. `preview.html` is a static mock of the window built
only from these tokens, with one screen per hash (`#main`, `#options`, `#peek`, `#live`,
`#attention`, `#notifs`, `#menu`, `#files`, `#diff`, `#commits`, `#branch`, `#palette`, `#chat`,
`#inbox`, `#away`, `#leader`, `#split`, `#context`, `#offline`;
add `,light` for the light theme).

The new client keeps every control and piece of information the GTK window has, listed in
`docs/client-parity.md`; this document changes how they look, never whether they exist. The
Spanish interface strings stay exactly as they are today.

## Brand

Hangar is the building where aircraft wait, get worked on and leave again; here the aircraft are
coding agents. The brand borrows the one visual system airfields already use to say "go, hold,
done" from far away: taxiway lighting. Moving agents glow taxiway green, an agent waiting for you
shows holding-point amber, finished work goes to the steel grey of a parked aircraft, and paused
work dims to lavender. The rest of the window is a quiet neutral black, dense like VS Code's layout
(activity bar, sidebar, tabs) and finished like Zed: hairline borders instead of
boxes, one accent, crisp type on whole pixels, motion only when something changes. Color is
spent on agent state and almost nowhere else, so the eye lands on amber first.

What changes from the current GTK window (`src/app.rs`, `CSS` constant):

- **Base:** `#141518` grey becomes a neutral black ramp with no blue in it, five steps instead
  of three, modeled on T3 Code: near-black work area, the sidebar a step lighter, raised
  surfaces a step above that, separated by 1 px borders rather than fills.
- **Accent:** `#82aaf0` becomes one blue, `#3B82F6`, spent only on primary buttons, links, focus
  rings and the active item; it no longer doubles as the "en pausa" color.
- **States:** "en pausa" gets its own hue (`#A99BFF`), "listo" moves from near-invisible
  `#565a68` to a readable neutral grey `#A1A1AA`. The four shapes stay as they are today.
- **Type:** the system font becomes bundled IBM Plex Sans and JetBrains Mono.

## Color, dark theme (default)

### Surfaces

| Token           | Hex       | Used for                                                      |
| --------------- | --------- | ------------------------------------------------------------- |
| `bg.base`       | `#121212` | Terminal, editor and diff area: the darkest, where work is    |
| `bg.panel`      | `#171717` | Sidebar, activity bar, status bar, tab strip                  |
| `bg.elevated`   | `#1E1E1E` | Active tab, popovers, menus, toasts, dialogs, inputs          |
| `bg.hover`      | `#242424` | Hover on rows, tabs and icon buttons                          |
| `bg.selected`   | `#2B2B2B` | Selected sidebar card, selected list row                      |
| `bg.attention`  | `#2B2517` | Attention row ("te necesita"); amber at about 10% over `bg.panel` |
| `border.subtle` | `#1F1F1F` | Dividers between panes, tab separators                        |
| `border.default`| `#2B2B2B` | Input and popover outlines, card outline on hover             |
| `border.strong` | `#3D3D3D` | Scrollbar thumb, outlines that must be seen                   |

Every surface is a pure grey (red, green and blue equal); a unit test in `src/tokens.rs` keeps
it so.

### Text

| Token            | Hex       | On `bg.panel` | On `bg.selected` | Used for                        |
| ---------------- | --------- | ------------- | ---------------- | ------------------------------- |
| `text.primary`   | `#EDEDED` | 15.31         | 12.09            | Titles, terminal-adjacent text  |
| `text.secondary` | `#A8A8A8` | 7.54          | 5.95             | Meta lines, inactive tabs       |
| `text.tertiary`  | `#969696` | 6.06          | 4.79             | Hints, timestamps, counters, inactive icons |
| `text.disabled`  | `#5C5C5C` | n/a           | n/a              | Disabled controls only          |

`text.secondary` and `text.tertiary` pass AA (4.5) on every surface, `bg.selected` included
(`text.tertiary` is 6.33 on `bg.base` and 5.64 on `bg.elevated`). `text.disabled` is for
controls that cannot be used; anything that carries information uses `text.tertiary`.
`the_main_text_pairs_meet_wcag_contrast_in_both_themes` in `src/tokens.rs` checks these pairs
in both themes.

### Accent

| Token              | Hex                    | Notes                                         |
| ------------------ | ---------------------- | --------------------------------------------- |
| `accent.default`   | `#3B82F6`              | Focus ring, active item edge, links, primary button: 5.09 on `bg.base`, 4.53 on `bg.elevated` |
| `accent.hover`     | `#60A5FA`              | Primary button hover                          |
| `accent.pressed`   | `#2563EB`              | Primary button pressed                        |
| `accent.on`        | `#121212`              | Text on an accent fill: 5.09 on `#3B82F6`      |
| `accent.soft`      | `#3B82F6` at 14% alpha | Selection in lists, search match background   |
| `danger`           | `#F87171`              | Destructive buttons, errors: 6.77 on `bg.base` |

### Session states

Each state has a color, a glyph and a motion, so it reads without color too (color blindness,
a glance from across the room). Contrast is the state color used as text, measured with the
WCAG 2.1 formula against each background it appears on. AA for normal text is 4.5.

| State (UI string) | Token            | Hex       | Glyph             | `bg.panel` | `bg.selected` | `bg.attention` |
| ----------------- | ---------------- | --------- | ----------------- | ---------- | ------------- | -------------- |
| trabajando        | `state.working`  | `#4FD18B` | ● filled dot, breathing | 9.24   | 7.30          | 7.85           |
| te necesita       | `state.needs`    | `#F2B84B` | ◉ ring with a dot, pulsing | 10.02 | 7.91          | 8.50           |
| listo             | `state.done`     | `#A1A1AA` | ○ empty ring      | 7.00       | 5.52          | 5.94           |
| en pausa          | `state.paused`   | `#A99BFF` | ⏸ two bars, static | 7.53       | 5.95          | 6.39           |

Every pair passes AA, most pass AAA (7.0).

Pull request badges reuse the same hues so they never compete with a fifth color: `pr.open` is
`state.working` green, `pr.draft` is `text.tertiary` drawn as an empty ring, `pr.merged` is
`state.paused` lavender and `pr.closed` is `danger`. The badge text stays `text.primary`; only
the dot carries the color.

## Color, light theme

Same roles, same names. Light is for daylight rooms and screenshots; dark is the default.

| Token            | Hex       |
| ---------------- | --------- |
| `bg.base`        | `#FBFBFD` |
| `bg.panel`       | `#F3F4F7` |
| `bg.elevated`    | `#FFFFFF` |
| `bg.hover`       | `#E9EBF0` |
| `bg.selected`    | `#DFE4F0` |
| `bg.attention`   | `#EAE6E3` |
| `border.subtle`  | `#E6E8ED` |
| `border.default` | `#D3D8E0` |
| `border.strong`  | `#B9C0CC` |
| `text.primary`   | `#1A1E26` |
| `text.secondary` | `#4A5263` |
| `text.tertiary`  | `#586070` |
| `text.disabled`  | `#A0A7B4` |
| `accent.default` | `#2563EB` |
| `accent.hover`   | `#1D4ED8` |
| `accent.on`      | `#FFFFFF` (5.17 on `#2563EB`) |
| `danger`         | `#BF3A3E` |

| State       | Hex       | `bg.panel` | `bg.selected` | `bg.base` | `bg.attention` |
| ----------- | --------- | ---------- | ------------- | --------- | -------------- |
| trabajando  | `#0F6B41` | 5.97       | 5.15          | 6.35      | 5.29           |
| te necesita | `#7F4900` | 6.69       | 5.78          | 7.12      | 5.93           |
| listo       | `#4C5668` | 6.73       | 5.81          | 7.16      | 5.96           |
| en pausa    | `#5A3DBF` | 6.69       | 5.78          | 7.12      | 5.93           |

`text.tertiary` light is 5.75 on `bg.panel` and 4.96 on `bg.selected`, so it passes everywhere.
The accent is 4.70 on `bg.panel` and 5.00 on `bg.base`.

## Type

Both families are under the SIL Open Font License 1.1, so the client can bundle the font files
inside the binary (`include_bytes!`) and look the same on Windows and Linux.

| Role     | Family           | Weights bundled     | Fallback chain                                                  |
| -------- | ---------------- | ------------------- | --------------------------------------------------------------- |
| UI       | IBM Plex Sans    | 400, 500, 600       | Segoe UI Variable, Segoe UI, Cantarell, Noto Sans, sans-serif   |
| Terminal | JetBrains Mono   | 400, 700, 400 italic | Cascadia Mono, Consolas, DejaVu Sans Mono, Noto Sans Mono, monospace |
| Symbols  | Noto Sans Symbols 2 | 400              | Used only for glyphs the mono font lacks                        |

IBM Plex Sans was drawn for an engineering company and has a mechanical, slightly squared
shape that suits a hangar better than a neutral grotesque; it stays legible at 12 px and has
full Spanish coverage. JetBrains Mono has tall lowercase letters, clear `0O` and `1lI`, and
complete box-drawing characters, which Claude Code uses for its input frame and tool output.
Claude Code also prints symbols such as `⏺`, `⎿` and `✻`; check that the mono font has each one
and let the symbol font fill the gaps, so no line shifts width. Turn off programming ligatures
in the terminal: they change what the agent's output looks like.

### Type scale

Sizes are logical pixels at 100% scale. The scale is compact on purpose; the window is a tool.

| Token          | Size | Line height | Weight | Used for                                     |
| -------------- | ---- | ----------- | ------ | -------------------------------------------- |
| `type.micro`   | 11   | 14          | 500    | Status bar, badge counts                     |
| `type.small`   | 12   | 16          | 400    | Card meta line, tab subtitle, hints          |
| `type.body`    | 13   | 18          | 400    | Default UI text, menus, inputs, buttons      |
| `type.strong`  | 13   | 18          | 600    | Card title, active tab title                 |
| `type.heading` | 15   | 20          | 600    | Panel and popover headers                    |
| `type.title`   | 20   | 26          | 600    | Dialog titles, empty states                  |
| `type.mono`    | 13   | 18 (1.385)  | 400    | Terminal cells                               |
| `type.mono.ui` | 12   | 16          | 400    | Branch names, paths and diff stats in the UI |

Sentence case everywhere. No all-caps labels; group headers in the sidebar use `type.small` in
`text.tertiary` and weight 500. Numbers in counters and the status bar use tabular figures.

## Spacing

Base unit 4 px. Values: `2, 4, 6, 8, 12, 16, 20, 24, 32, 48`.

| Token                  | Value | Where                                          |
| ---------------------- | ----- | ---------------------------------------------- |
| `size.activitybar`     | 44    | Width of the activity bar                      |
| `size.sidebar`         | 370   | Default sidebar width, as today (min 280, max 520) |
| `size.tab`             | 34    | Tab strip height                               |
| `size.statusbar`       | 24    | Status bar height                              |
| `size.card_icon`       | 28    | Project icon button beside each card           |
| `size.row`             | 26    | One-line list row (file explorer, menus)       |
| `size.control`         | 28    | Buttons and inputs                             |
| `size.icon`            | 16    | Icons; activity bar icons are 20               |
| `space.pane`           | 12    | Inner padding of panels                        |
| `space.terminal`       | 10 x 14 | Terminal padding, vertical x horizontal      |

## Radii

| Token          | Value | Where                                        |
| -------------- | ----- | -------------------------------------------- |
| `radius.xs`    | 3     | Badges, inline code, scrollbar thumb         |
| `radius.sm`    | 5     | Buttons, inputs, sidebar cards, tabs (top)   |
| `radius.md`    | 8     | Popovers, menus, toasts                      |
| `radius.lg`    | 12    | Dialogs, command palette                     |
| `radius.icon`  | 22%   | App icon tile (112 of 512)                   |

Panes have no radius: they meet edge to edge, divided by `border.subtle`.

## Borders

One width: 1 px, aligned to the pixel grid (on a 1.5x display it becomes 2 device pixels, never
1.5). Pane dividers use `border.subtle`. The focus ring is 2 px `accent.default` drawn outside
the control with 1 px offset, and it shows for keyboard focus only.

## Elevation

Only floating layers have shadows; panes are flat. The GPU client draws a shadow as one
blurred, offset quad under the layer plus a 1 px `border.default` outline.

| Token            | Layer                 | Shadow (dark)                         | Shadow (light)                       |
| ---------------- | --------------------- | ------------------------------------- | ------------------------------------ |
| `elevation.0`    | Panes                 | none                                  | none                                 |
| `elevation.1`    | Popovers, menus, tooltips | y 4, blur 16, `#000000` at 40%    | y 4, blur 16, `#1A1E26` at 12%       |
| `elevation.2`    | Toasts                | y 8, blur 24, `#000000` at 45%        | y 8, blur 24, `#1A1E26` at 14%       |
| `elevation.3`    | Dialogs, palette      | y 16, blur 48, `#000000` at 55%       | y 16, blur 48, `#1A1E26` at 18%      |

Behind a dialog, the window gets a scrim of `#000000` at 40% (dark) or `#1A1E26` at 20% (light).

## Motion

| Token              | Duration | Easing                     | Used for                                   |
| ------------------ | -------- | -------------------------- | ------------------------------------------ |
| `motion.instant`   | 80 ms    | linear                     | Hover color changes                        |
| `motion.quick`     | 120 ms   | cubic-bezier(.2,0,0,1)     | Selection, tab switch underline            |
| `motion.panel`     | 160 ms   | cubic-bezier(.2,0,0,1)     | Popover and menu open, panel resize snap   |
| `motion.toast`     | 220 ms   | cubic-bezier(.2,0,0,1)     | Toast enters; leaves in 160 ms             |
| `motion.working`   | 2400 ms  | ease-in-out, loop          | "trabajando" dot opacity 100% to 55%       |
| `motion.needs`     | 1200 ms  | ease-in-out, loop          | "te necesita" ring glow, 3 cycles then steady |

The amber pulse stops after three cycles so a waiting agent does not flicker for an hour; the
attention row and the dock badge keep saying it. When the system asks for reduced motion, every
loop stops and transitions become instant. The client redraws only while an animation runs.

## Terminal palette

Tuned to `bg.base`; contrast is against `#121212` (dark) and `#FBFBFD` (light). Index 0 is a
background color and is not meant for text. Claude Code prints dim text as bright black, so
index 8 is kept at 4.0 or above.

| Index | Name           | Dark      | Contrast | Light     | Contrast |
| ----- | -------------- | --------- | -------- | --------- | -------- |
| fg    | foreground     | `#E5E5E5` | 14.87    | `#252A33` | 13.94    |
| 0     | black          | `#1E1E1E` | 1.12     | `#1A1E26` | 16.16    |
| 1     | red            | `#F87171` | 6.77     | `#BF3A3E` | 5.22     |
| 2     | green          | `#4FD18B` | 9.66     | `#0F6B41` | 6.35     |
| 3     | yellow         | `#F2B84B` | 10.47    | `#7F4900` | 7.12     |
| 4     | blue           | `#60A5FA` | 7.37     | `#2563EB` | 5.00     |
| 5     | magenta        | `#C79BFF` | 8.53     | `#7A36B0` | 6.81     |
| 6     | cyan           | `#5CCFD6` | 10.13    | `#0A6577` | 6.47     |
| 7     | white          | `#D4D4D4` | 12.64    | `#586070` | 6.12     |
| 8     | bright black   | `#808080` | 4.74     | `#626A7A` | 5.26     |
| 9     | bright red     | `#FF9A94` | 9.19     | `#C0392F` | 5.25     |
| 10    | bright green   | `#84E6B4` | 12.45    | `#16804F` | 4.80     |
| 11    | bright yellow  | `#FFD27A` | 13.16    | `#9A5A00` | 5.30     |
| 12    | bright blue    | `#93C5FD` | 10.39    | `#1D4ED8` | 6.48     |
| 13    | bright magenta | `#DBBDFF` | 11.36    | `#8F44CC` | 5.25     |
| 14    | bright cyan    | `#8BE3E8` | 12.71    | `#0A7486` | 5.27     |
| 15    | bright white   | `#F5F5F5` | 17.18    | `#252A33` | 13.94    |

The cursor is `#B4CBFF` dark (T3 Code's terminal cursor) and `accent.default` light; selection
is `#3A404D` dark and `#D6E2FB` light, and the cursor line in a
focused pane is not highlighted.

## Components

Each note names the lines of `docs/client-parity.md` it covers. Every tooltip and label is the
Spanish string the GTK window uses today.

**Activity bar** (parity 134, 137-141). 44 px wide on `bg.panel`, icons 20 px in
`text.tertiary`, `text.primary` on hover. It holds the views of the session on screen, in this
order: bandeja, then after a divider terminal, conversación, then after another divider árbol de archivos, cambios, commits, rama and
buscar. Each icon keeps today's tooltip with its shortcut ("Cambios: lo que todavía no está
commiteado (Ctrl+Shift+D)"). The active view gets a 2 px `accent.default` bar on its left edge
and a `text.primary` icon, never a filled square.

**Sidebar header** (parity 14-23). Row one: "Sesiones" in `type.strong` with the count in
`text.tertiary`, then icon buttons for notificaciones (bell plus the unread count in
`state.needs`, shown only when there is something), the lid switch, modo panel and the sidebar
toggle. Row two: "+ sesión" and "+ worktree" as small secondary buttons, and "Opciones" on the
right as a ghost button that turns `accent.soft` while its popover is open. The footer under the
list keeps the shortcut line ("Ctrl+K buscar en todo · F1 abrir archivo · ...") in `type.micro`
`text.tertiary`.

**Session cards** (parity 27-52). The project icon button sits beside the card, 28 px,
`radius.sm`, `bg.elevated` with a `border.default` edge: the committed logo, the owner's GitHub
avatar drawn round, an emoji, or letters on a project color; a dashed "·" when the folder is in
no known repo. It is a sibling of the card, never inside it. The card itself, `radius.sm`, has a
2 px left edge in the state color on every card, at 75% opacity and full when selected.

- **Row 1:** state glyph with its tooltip, project chip (12 px icon plus name, `type.micro` on
  `bg.elevated`), spacer, unread bell in `state.needs`, agent glyph (✳ ⬢ ✦ ◈ ▰ ▸) in
  `text.tertiary` with the agent name as tooltip, close "×". The first click on "×" turns it
  into a "¿cerrar?" pill in `danger` at 16% fill.
- **Row 2:** the title in `type.strong`, wrapped to two lines, never truncated to one.
- **Row 3:** "⎇ branch" in `type.mono.ui` `text.secondary` ("(sin rama)" when there is none),
  the "principal" pill in `accent.default` on `accent.soft` for the default branch, and the
  status line on the right. The status line is the age ("ahora", "hace 33 min") in
  `text.tertiary`, or a waiting reason: "te necesita" and "trabada" in `state.needs`, "terminó,
  sin contestar" and "dormida" in `text.secondary`. It is the only part of the card that opens
  the hover card, so it gets a dotted underline on hover.
- **Row 4, only when the last reply ends with the "⏭️ Te necesito para:" footer:** "te
  necesita: <what>" in `state.needs`, or "no te necesita" in `text.tertiary`.
- **Row 5, only when there is a pull request:** one pill per PR, `type.mono.ui` "#N" after a
  7 px dot in the PR color (`pr.open`, `pr.draft` as an empty ring, `pr.merged`, `pr.closed`),
  tooltip "PR #N <state>". A card never shows an empty row.

A "te necesita" card is tinted with `state.needs` at 7%. The selected card fills `bg.selected`;
the card whose hover card is open gets `bg.hover` and a `border.default` outline. Group headings
read "<title> (N)" in `type.small` weight 500, with a disclosure chevron. Empty lists show
today's two texts centered in `text.tertiary`.

**Attention row** (parity 86-88). Today's single line, "◉ Te necesita: <title> · <project>",
full width, 32 px, `bg.attention` fill, 2 px `state.needs` left bar, "Te necesita:" in
`state.needs` weight 600, ellipsized. Clicking it or Ctrl+Shift+A goes to that session. It
ignores the filters.

**Attention mode** (parity 76, 89). While "◉ solo lo que te espera" is on, a chip with an
`accent.default` outline and `accent.soft` fill sits above the attention row, and the list
shows only the groups te necesita, trabajando and listo; paused sessions never appear.

**Options popover** (parity 70-81). Opens under "Opciones", 600 px wide in two columns,
`bg.elevated`, `radius.md`, `elevation.1`, arrow pointing at the button. Left column: the
attention mode toggle as a full-width row with its shortcut; "Estado" as round toggles, one per
state with its glyph, plus "🔔 sin leer" and "Todos", each on toggle tinted with its own state
color at 14%; "Agrupar por" as a segmented control (Ninguno, Estado, PR, Proyecto); "Ordenar
por" as a dropdown whose list shows the five sorts with a check on the current one; "Filtros" as
two checkboxes. Right column: "Proyecto" with the "Buscar proyecto" field and the list headed by
"Todos los proyectos"; "Vistas" as rows with the number of filters each sets and a "×" ("Borrar
esta vista"), then "Guardar la vista actual" (asks "Nombre de la vista") and "Quitar la vista y
limpiar los filtros" with Ctrl+Shift+X. With no views the list reads "Todavía no guardaste
ninguna vista".

**Hover card** (parity 93, 97-104). Opens to the right of the sidebar, arrow on the status line
that opened it, 440 px, `bg.elevated`, `radius.md`, `elevation.1`. Title in `type.heading`, then
"<project> · <state>" with the glyph, "⎇ branch", "Última actividad: ...", and the folder in
mono. Sections are headed in `type.micro` `text.tertiary`: "Te está preguntando" shows the last
screen lines in mono on `bg.base` with a 2 px `state.needs` left border; "Lo último" draws the
markdown; "Links" and "Abrir" are rows of 24 px outline buttons with an icon per kind (ticket,
pull request, repository, artifact) and the URL as tooltip. The reply field "Responder sin
entrar…" and the send button ("Enviar (Enter)", then "Enviado") close the card.

**Live preview** (parity 94-96). The same card, 560 px, for a running session: title,
"<project> · trabajando", the hint "En vivo. Lo que escribas acá le llega a esta sesión; Esc o
sacar el puntero cierra." in `text.tertiary`, then the session's own terminal, 300 px high, with
an `accent.default` border because it has the keyboard, and the reply field under it.

**Card menu** (parity 56-66). A menu, 270 px, `radius.md`, sections headed in `type.micro`
`text.tertiary`: "Abrir en", "Copiar", "Marcar como" (the four states with their glyphs, then
"🔔 leída" or "🔔 sin leer"), "Worktree" ("Borrar el worktree…" in `danger`), and "Quitar
<project> de Hangar". Rows 26 px, hover `accent.soft`.

**Notifications** (parity 256). Popover under the bell, 340 px: "Notificaciones" with "Marcar
leídas" and "Vaciar" as ghost buttons, then one row per event, newest first, with the glyph,
the event and "<project> · <age>". Read rows drop to 65% opacity. Empty, it reads "Nada por
ahora".

**Session header and tabs** (parity 132-136, 145-157). A 40 px row above the tabs: state glyph,
the session name as a button that renames ("Renombrar (Ctrl+Shift+R)"), "⎇ branch" and the
path in mono, and on the right the VS Code and folder buttons. The 34 px tab strip on
`bg.panel`: inactive tabs in `text.secondary`, the active tab on `bg.base` so it joins the
content, with a 2 px `accent.default` line on top. The terminal tab carries the session's state
glyph; a file tab with unsaved edits shows a dot instead of "×"; "Commits", "Rama" and "Buscar"
tabs are icon only with a tooltip. "+" at the end opens another terminal ("Otra terminal en este
worktree").

**File explorer** (parity 162-171). 268 px pane on `bg.panel`. Header: the worktree name and
four icon buttons (archivo nuevo, carpeta nueva, plegar todo, volver a leer). Rows 24 px with a
disclosure chevron, a 14 px file badge tinted by language, and the git mark on the right (`M` in
`state.needs`, `A` in `state.working`, `D` in `danger`, `?` in `text.tertiary`); a changed file
also colors its name, and folders roll the mark up. The inline box for new names and renames is
a 22 px field with an `accent.default` border and the stem preselected. The right-click menu
keeps all thirteen entries in today's order, "Borrar" in `danger`.

**Editor** (parity 175-186). Code in `type.mono` on `bg.base`, line numbers in `text.tertiary`
(current line number in `text.primary`), the current line on `bg.hover`, a 1 px
`border.subtle` margin at 100 columns, bracket pairs outlined in `border.strong`. Syntax colors
come from the terminal palette: keywords magenta, strings green, functions blue, types cyan,
numbers yellow, comments bright black in italic. The find bar floats top right on `bg.elevated`
with "Buscar", "Reemplazar por", "Reemplazar", "Todo" and the "N de M" count; matches use
`state.needs` at 28%, the current one also outlined. The definition hover is a 420 px
popover with the signature in mono, the doc comment, and "Ctrl+click para ir · F12 desde el
cursor". The status bar under the editor reads "línea N, columna M · <language>" with the
selection size.

**Diff, commits and branch** (parity 191-199). All three share one patch view on `bg.base`. A
38 px header names the view and its counts, then the "Solo el diff" / "Archivo completo"
segmented control and "Volver a leer". The file list on `bg.panel` shows mark, name in mono,
folder in `text.tertiary` and "+N -N". In the patch, each file gets a band on `bg.elevated`
with its stats; hunk headers sit on `accent.default` at 8%; added lines on the `diff.added_bg`
band with `diff.added_fg` text, removed lines likewise in red, and the changed words inside a
line get a stronger 22% highlight. Commits adds a left list filtered by "Filtrar por mensaje o
autor", with "los últimos N commits", subject, short hash in `accent.default`, author and age;
the selected commit shows its message and files beside the patch. Rama names the branch and
the base it compares against ("contra origin/HEAD"), groups files by folder, and shows the
branch's PR pill in the header.

**Ctrl+K palette** (parity 237-242). Centered 680 px dialog, `radius.lg`, `elevation.3`, over a
scrim. A 48 px field with today's placeholder, then results grouped as Sesiones, Vistas y
worktrees, and Acciones. Each row starts with its kind and glyph ("▣ sesión", "☰ vista", "⎇
worktree", "⌁ acción", "chats" for closed free chats), then the name, a `text.tertiary`
subtitle, the matched link in `accent.default` ("tiene PR #87") and the shortcut on the right.
The highlighted row fills `accent.soft`. The footer lists ↑↓, Enter and Esc and reminds that a
pasted PR, ticket or artifact finds the sessions holding it.

**Conversation** (parity 211-225). Messages in a centered column at most 820 px wide. "vos" and
"el agente" head each message in `type.small` weight 600; your messages sit in a `bg.elevated`
bubble, the agent's are bare markdown. Each message has "Copiar" on the right, which turns into
"Copiado" in `state.working`. Tools and thoughts collapse into one 28 px row on `bg.panel`
("pensó · ..."), a failed tool shown in `danger`, "sin respuesta todavía" in italic. Code blocks
and tables use `bg.panel` with `border.default` edges; file paths are links. Image thumbnails
are 96 x 60. The composer has an `accent.default` border while focused, the "/" (Comandos y
skills), clip and microphone buttons on the left and "Enviar (Enter)" as the primary button;
under it the key row keeps the five keys with today's labels.

**Buttons.** 28 px, `radius.sm`, `type.body` weight 500, 12 px horizontal padding; a small
variant is 24 px. Primary: `accent.default` fill, `accent.on` text. Secondary: `bg.elevated`
fill, 1 px `border.default`, `text.primary`. Ghost: no fill, `text.secondary`, `bg.hover` on
hover. Destructive: `danger` fill, `#1A0B0B` text (7.09); the light theme uses white text on
`#BF3A3E` (5.40).

**Inputs.** 28 px, `bg.base` inside popovers and `bg.elevated` elsewhere, 1 px `border.default`,
`radius.sm`, placeholder in `text.tertiary`. Focus replaces the border with the 2 px accent
ring. Errors show a 1 px `danger` border and a `type.small` line below in `danger` that says
how to fix it.

**Toasts.** Bottom right, 12 px above the status bar, 360 px wide, `bg.elevated`, `radius.md`,
`elevation.2`, a 3 px left bar in the state or `danger` color. Title `type.strong`, body
`type.small`, one optional action button (ghost). Auto-dismiss after 5 s unless an action is
pending; at most three stack, newest at the bottom. They are the in-window echo of the desktop
notification, not a replacement for it.

**Status bar.** 24 px on `bg.panel`, `type.micro`. Left: branch and diff stats for the session
on screen. Right: one count per state, each with its glyph ("3 trabajando", "2 te necesitan"),
then the daemon connection state. This bar is new; nothing that exists today moves into it.

## Pieces added on top of parity

These follow `docs/client-improvements.md`, which says why each exists and which parity items it
builds on. None of them removes or replaces a parity item.

**`📍 Estado` line on cards** (`#main`, `#peek`). One line in `type.small` `text.secondary`
(`text.primary` on the selected card), under the branch row and above "te necesita: ...", shown
only for sessions whose last reply has the footer. The hover card shows it in full in
`type.body` above "Te está preguntando".

**CI mark and server chip on cards.** The PR pill gets a 10 px mark after the number when CI is
done or running: ✓ in `state.working`, ✕ in `danger`, ◌ in `text.tertiary`. A session with a
running local server gets a chip in `type.mono.ui` with a 6 px `state.working` square, on the
same row as the PR pills; clicking it opens the URL.

**Bandeja** (`#inbox`). A main-area screen with no tab strip. Left, 300 px on `bg.panel`: the
queue, oldest first, each row with glyph, title and "pregunta hace ..."; the current row fills
`bg.selected` with a 2 px `state.needs` inner left edge; snoozed sessions sit below under
"Pospuestas" with a clock icon at 75% opacity. Right: project icon at 36 px, title in 17 px
weight 600, ticket and PR buttons, the `📍 Estado` line, the question in 15 px, then one 36 px
row per menu option with its number as a key cap; the highlighted option has an
`accent.default` border on `accent.soft`. The reply field is 36 px. The header lists the keys as
key caps (`type.mono` 11 px weight 600 on `bg.elevated`, 2 px bottom border) followed by their
action in `text.tertiary`; the same key cap style is used everywhere a key is named.

**Mientras no estabas** (`#away`). A 720 px sheet, `radius.lg`, `elevation.3`, over a scrim.
Header: title in 17 px weight 600, the time away in `text.tertiary`, "Marcar todo como visto" on
the right. Body groups in the order te preguntaron, terminaron, pull requests, siguen
trabajando; each row is glyph, title, age on the right, and the `📍 Estado` line under it in
`text.secondary`. The keyboard row fills `accent.soft`. "Siguen trabajando" is one line of
names, not rows, since nothing changed there.

**Leader guide** (`#leader`). Opens 500 ms after `Ctrl+Space` when no second key came, docked to
the bottom of the main area, `bg.elevated`, `radius.md` (10 px), `elevation.2`. A header names
the chord, then four columns (Sesiones, Vistas, Buscar y abrir, Paneles y modo), each entry a
key cap and its action; a `+` in `accent.default` marks keys that open another level. While the
sidebar has the keyboard, the focused card gets a 2 px `accent.default` outline and every card
shows its `Alt` number in a 16 px `accent.default` badge on the corner of its project icon.

**Paneles** (`#split`). The main area turns into a grid with 6 px gutters on `bg.panel`; each
pane is `bg.base`, `radius.sm`, `border.default`, with a 28 px header (glyph, title, branch in
mono). The focused pane gets a 1 px `accent.default` border plus a 1 px ring; a pane whose
session asks gets a `state.needs` border whether focused or not. The header of the main area
lists the `w` keys.

**Dictation pill** (`#split`). A 40 px pill centered above the status bar, `bg.elevated`,
`elevation.2`: a red recording dot with a 25% halo, "Dictando", seven level bars in
`accent.default`, the elapsed time in mono, and where the text will land. It exists only while
`F8` is held.

**No molestar in the status bar** (`#split`). A moon icon and "No molestar · 42 min" in
`state.paused`, before the daemon state.

**Contexto** (`#context`). A 340 px panel on the right of the main area, `bg.panel`, sections
divided by `border.subtle`: Pull request (pill, title, a `text.tertiary` summary line, one 24 px
row per check with ✓ ✕ ◌ and its time, "Abrir el PR"), Ticket, Servidores locales (8 px dot,
green when it answers, `text.disabled` when stopped, chip with the name), Rama, Estado (both
footer lines), Links.

**Ctrl+K with preview** (`#palette`). The dialog widens to 1000 px: results on the left, a
400 px preview on the right with the session's glyph and title, a meta line, PR and server
rows, the last terminal lines in a `bg.base` box, and the actions list that `Tab` opens, the
first action highlighted with its `Enter` cap. Matched letters in results are `accent.default`
weight 600. Results start with "Recientes".

**Offline bar** (`#offline`). A 40 px bar at the top of the main area on `danger` at 12% over
`bg.panel`, with a 40% `danger` bottom border: plug icon, "Sin conexión con hangard." in weight
600, what still works, the retry count and "Reintentar". The terminal under it drops to 45%
opacity and 40% saturation. The status bar's daemon dot turns `danger`.

**Activity bar.** "Bandeja" is the first icon, above terminal and conversación, with a divider
after it.

## Logo

`logo.svg` is the app icon: a hangar arch whose open door is a terminal block cursor, the bay
where an agent works. The arch is `text.primary` on a `bg.panel` tile with a 1 px
`border.default` edge; the door-cursor is `accent.default`, the one touch of blue. The arch spans 56% of the tile and its stroke is 60 units of
512, so at 16 px the arch is still about 1.9 px thick and the cursor about 2.4 px wide. `logo-mono.svg` is
the bare glyph in `currentColor` for single-color places (tray icon, favicon masks).
`wordmark.svg` sets the icon next to "hangar" drawn as monoline lowercase letters whose arches
(`h`, `n`, `r`) reuse the logo's arch, in `text.primary` for dark backgrounds.
