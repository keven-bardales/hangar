# Typography

How hangar-next sets its text, and where each number comes from. The reference is T3 Code
(`apps/web/src/index.css` and the Tailwind classes of its components), whose text reads well
on Windows and Linux alike. The views read the scale from `crates/hangar-next/src/typography.rs`;
`brand/tokens.toml` mirrors it under `[type]`.

## What T3 Code does

These are the values in T3's source, so a change here can be checked against them.

| What                        | T3 value                                                              |
| --------------------------- | --------------------------------------------------------------------- |
| Interface font              | `-apple-system, BlinkMacSystemFont, "Inter Variable", "Segoe UI", system-ui` |
| Code font                   | `ui-monospace, "SF Mono", Menlo, Consolas, "Liberation Mono", monospace` |
| Root size                   | 16 px (`DEFAULT_INTERFACE_FONT_SIZE`)                                |
| Code size                   | 13 px (`DEFAULT_CODE_FONT_SIZE`), inline code 0.85 em                 |
| Prompt size                 | 14 px (`DEFAULT_PROMPT_FONT_SIZE`)                                   |
| Sizes in components         | `text-xs` 12 px (1034 uses), `text-sm` 14 px (550), `text-2xs` 11 px (174), `text-base` 16 px (49), `text-lg` 18, `text-xl` 20; `text-3xs` 10 px |
| Weights in components       | `font-medium` 500 (449 uses), `font-semibold` 600 (121), `font-normal` (63), `font-bold` (3) |
| Line heights                | `leading-relaxed` 1.625 for prose (64 uses), `leading-snug` 1.375 for code blocks, Tailwind's default 1.5 elsewhere; `text-2xs` 1/0.6875, about 16 px |
| Letter spacing              | none on body text; `tracking-widest` only on small uppercase labels   |
| Text colors                 | `text-foreground` (neutral-100 dark), `text-muted-foreground` (neutral-400 dark) for secondary text; chat prose at 90 % of the foreground |
| Smoothing                   | `-webkit-font-smoothing: antialiased` (grayscale), on by default      |
| Chat prose                  | `text-sm leading-relaxed`: 14 px on a 1.625 line                      |
| Paragraph, list, quote, code block spacing | `margin: 0.65rem 0` (10.4 px between blocks), none before the first or after the last |
| Headings in chat            | weight 600, line height 1.3, margin `1.25rem 0 0.5rem` (20 px above, 8 below); h1 1.25 rem (20 px), h2 1.125 rem (18), h3 1 rem (16), h4 to h6 0.875 rem (14), h6 in the muted color |
| Lists                       | indent `1.25rem` (20 px); `li + li` 0.25 rem (4 px); bullets disc, then circle, then square; numbers decimal with tabular digits, nested lower-alpha then lower-roman |
| Links in chat               | `--info-foreground` (blue-400 dark), no underline at rest; on hover a dotted underline (a 0.75 px dot every 4 px) |
| Links in components         | `underline-offset-2` (28 uses) or `-4` (8)                            |
| Inline code                 | background foreground at 10 %, radius 0.25 rem (4 px), padding 0.1 em 0.35 em, size 0.85 em, the foreground color |
| Code block                  | border 1 px, radius 0.5 rem (8 px), the muted background, padding 0.8 rem 0.9 rem (13 by 14 px) |
| Blockquote                  | a 2 px bar at 35 % of the text color, 0.8 rem (13 px) inside it, the text keeps its color |
| Strong                      | weight 700                                                            |

## What Hangar uses

### Fonts

Every font is bundled in `crates/hangar-next/assets/fonts` with its OFL license next to it, so
Windows and Linux draw the same letters and no system font configuration is involved.

| Font                 | Files                                     | Used for                                   |
| -------------------- | ----------------------------------------- | ------------------------------------------ |
| Inter 4.1            | Regular, Medium, SemiBold, Italic         | All interface text: titles, buttons, branches, key hints, PR numbers, server names, tooltips, prose |
| JetBrains Mono       | Regular, Bold, Italic                     | Terminals, the editor, code blocks, paths, file names in the code view, commit hashes, search hits, terminal lines in the hover card |
| Noto Sans Symbols 2  | Regular                                   | State glyphs (`●`, `⏸`) on cards and tabs  |
| Lucide 0.564 (ISC)   | `Lucide.ttf`, cut to the icons the window draws | Every icon of the window; see `docs/ui.md`, "Icons and controls" |

`typography::UI`, `UI_MEDIUM` and `UI_STRONG` are Inter at 400, 500 and 600. Inter replaced
IBM Plex Sans; `hangar-editor` names the same family. A test
(`typography::tests::inter_is_bundled_in_every_weight_the_views_ask_for`) asks fontdb for each
weight and for italic and checks it gets that face and not a fallback.

### Scale

| Constant   | Size  | Where                                                         |
| ---------- | ----- | ------------------------------------------------------------- |
| `TINY`     | 10 px | Badges, the digit before a chip                               |
| `MICRO`    | 11 px | Metadata, counters, key hints, section labels                 |
| `SMALL`    | 12 px | Secondary lines, buttons, branches, tooltips                  |
| `BODY`     | 13 px | Default interface text, code                                  |
| `READ`     | 14 px | Prose, titles of cards and dialogs                            |
| `HEADING`  | 16 px | Headings of panels and overlays                               |
| `TITLE`    | 20 px | The largest title                                             |

The old literals were mapped to the nearest step, rounding half sizes up: 10.5 to 10, 11.5 to
12, 12.5 to 13, 15 to 16. Glyph sizes (`text(glyph).font(SYMBOLS).size(..)`) stay literal,
because they size an icon, not text.

| Line height     | Value | Where                                                     |
| --------------- | ----- | --------------------------------------------------------- |
| `UI_LINE`       | 1.4   | Tooltips, the hover card's status line                    |
| `READ_LINE`     | 1.625 | Empty states, notes in the artifact viewer; chat prose    |
| `HEADING_LINE`  | 1.3   | Headings                                                  |

Weights: 400 for text, 500 (`UI_MEDIUM`) for labels and section names, 600 (`UI_STRONG`) for
titles. Iced 0.14 has no letter spacing on its text widgets (cosmic-text 0.15 has
`Attrs::letter_spacing`, but iced does not pass it), so Hangar sets none, as T3 does on body text.

### Links outside the conversation

`typography::link(label, size, accent)` draws a link as T3 does: the accent color and no
underline at rest, underlined while the pointer is on it (iced's `hover` widget swaps in a
`rich_text` span with `underline(true)`). The sidebar's hover card and the artifact viewer's
link chips (`artifacts::link_chip`) and the Contexto panel's links (`panel::link_button`) use
it. Iced underlines with a solid line, not T3's dotted one.

The terminal's link tooltip (`shell::link_tip`) keeps its one line of text, "Ctrl+clic abre
<address>", because the terminal itself underlines the link under the pointer.

## How text is rendered, and what can be tuned

Measured in the iced 0.14 source (`iced_wgpu`, `cryoglyph`, `cosmic-text` 0.15):

- **Anti-aliasing** of text is grayscale: cosmic-text renders every glyph with
  `Format::Alpha`, so there is no subpixel (ClearType) rendering to turn on or off. This is
  what T3 asks for with `-webkit-font-smoothing: antialiased`.
- **`Settings::antialiasing`** (`antialiasing()` in `app.rs`) is MSAA x4 for triangles
  (canvas drawings and meshes). It does not touch text. It is off unless `HANGAR_MSAA=1`.
- **Hinting** is on: cosmic-text hints unless a glyph carries `CacheKeyFlags::DISABLE_HINTING`,
  and iced never sets it. There is no setting.
- **Subpixel positioning** is on: glyphs are cached in four horizontal bins, so text is laid
  out at fractional positions rather than snapped to whole pixels.

So the font itself is the lever. Inter was drawn for screens at 11 to 16 px, which is the
range the scale uses.

Before and after pictures: `HANGAR_SNAPSHOTS=<folder> cargo test -p hangar-next snapshots --
--ignored` writes `terminal-wgpu.png`, `chat-wgpu.png` and `code-wgpu.png`, drawn by the same
wgpu renderer the window uses.

### Linux

Nothing in this setup reads fontconfig: the fonts come from the binary, so a Linux machine
without Inter or JetBrains Mono installed draws the same text. The one system font still read
is the terminal family a user names in `config.json`, which `app::apply_family` measures and
replaces with JetBrains Mono when it does not measure as monospace.

## For the conversation view

The message blocks of `app/chat.rs` (`App::blocks_drawn`) follow these steps, with
`crate::typography as ty`. Two are partial: lists keep one bullet, `•`, because
`hangar_chat::md` flattens nested lists, so a depth to pick `◦` or `▪` from is not known; and
step 11 is not applied yet, so the conversation's times and tool names keep their 11 px.
Links get their underline while hovered from `chat::select::Selectable`, which draws it.

1. **Prose:** paragraphs, list items and quotes at `ty::READ` (14 px) with
   `.line_height(ty::READ_LINE)`. Today `blocks_view` draws them at 14 px on iced's default
   1.3 line.
2. **Space between blocks:** 10 px (T3's 0.65 rem), so `column![].spacing(10)` in
   `blocks_view` instead of 8; nothing before the first block or after the last.
3. **Headings:** weight 600 (`ty::UI_STRONG`), `.line_height(ty::HEADING_LINE)`, sizes 20, 18,
   16 and 14 px for levels 1, 2, 3 and 4 to 6, level 6 in `p.text.secondary`; 20 px above a
   heading that is not the first block and 8 px under it.
4. **Lists:** 20 px indent for the marker column, 4 px between items, bullets `•`, `◦`, `▪`
   by depth; numbers in `p.text.tertiary`.
5. **Links:** `ty::link(label, ty::READ, color(p.accent.default))`, so they are the accent with
   no underline until hovered.
6. **Inline code:** JetBrains Mono at 0.85 of the line's size (12 px in 14 px prose), the text
   color `p.text.primary`, on a chip of the primary text color at 10 % opacity, radius 4,
   padding 1 by 5 px.
7. **Code blocks:** JetBrains Mono at `ty::BODY` (13 px) with `LineHeight::Relative(1.375)`,
   a 1 px `p.border.subtle` border, radius 8, `p.bg.panel` background, padding 13 by 14 px.
   Today they are 12.5 px with no line height set.
8. **Blockquote:** replace the filled box with a 2 px bar on the left in the text color at 35 %
   opacity, 13 px between the bar and the text, no background; the text keeps its color.
9. **Strong:** `ty::UI_STRONG`; Inter Bold is not bundled, and 600 reads as bold at 14 px.
10. **Italic:** `Font { style: Style::Italic, ..UI }` now finds the bundled Inter Italic instead
    of slanting the upright face.
11. **Secondary text in the conversation** (times, tool names, "pensando"): `ty::SMALL` or
    `ty::MICRO` in `p.text.secondary`, weight 500 for labels.
