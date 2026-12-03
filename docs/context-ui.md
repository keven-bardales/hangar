# Artifacts, readable links and the contextual UI

> The GTK window this document compares against was removed on 2026-12-02 (`docs/decisions.md`,
> "The GTK window is removed; hangar-next is the app"). What it says about that window is history.

Design for spec S21 of `odd/tasks/session-daemon.md` (task D3; T34 builds it). Line numbers
were read on 2026-11-28; `crates/hangar-next` had uncommitted work that day, so its numbers
drift fastest. Search for the named function when a line does not match.

## The problem, with a real example

A session publishes a page with Claude's Artifact tool. Hangar notices the link in the
transcript and shows it in the session's hover card (the preview that opens when the pointer
rests on a card's status line). The button reads `artifact 8v511z0b`: the word "artifact" and
the first eight characters of the page's id. With three artifacts in one session, the user sees
three buttons that differ only by random letters, and the only thing a button does is open
claude.ai in the browser. The Contexto panel (the panel on the right of hangar-next that shows a
session's pull request, ticket and servers) is worse: its "Links" section uses the whole URL as
the button text.

The user asked for three things (S21, quoted in full in the task file):

1. See a session's artifacts inside Hangar, and view HTML or Markdown formatted or as source,
   at his choice.
2. Show links with a readable name instead of `artifact8v511z`.
3. Review every other place that shows contextual information, and make it more readable, more
   accessible and more useful.

Terms used below:

- **Artifact**: a page Claude published with its Artifact tool, at a URL such as
  `https://claude.ai/artifact/K6YXDWMR6PjCvyobRDixCE`. It is built from a local file
  (HTML, or Markdown that the tool turns into HTML).
- **Link record**: `LinkRecord` in `crates/hangar-core/src/config.rs:41`, the list of links a
  session holds. `attached` comes from `hangar link`, `found` from reading the transcript.
- **Typed artifact**: an artifact created from a claude.ai template (a deck, a design, a
  whiteboard). Its page runs the template's own scripts from claude.ai, so the local files alone
  do not show it.

## How links are collected today

`crates/hangar-core/src/session_links.rs` recognises four kinds: GitHub pull request, Jira,
Linear and Claude artifact (plus a bare ticket key). `scan` (`session_links.rs:226`) reads the
new lines of a transcript, `extract` (`:139`) picks every recognised URL out of the raw line
text, and `remember` keeps each link once, up to 200. Only URLs are kept: no title, no path.

Three facts shape the design:

- **Only the GTK window scans.** `rescan_links` in `src/app.rs:3842` runs the scan in the
  window and sends the record to hangard with `ClientMessage::Update { links }`
  (`crates/hangard/src/server.rs:244`). hangard itself never scans; its transcript reader
  (`crates/hangard/src/daemon.rs:1264`) reads only the footer and usage. With hangar-next as
  the only client, `found` stops growing. This must move to hangard before the switch.
- **The scanner keeps template URLs as if they were the session's artifacts.** The result of an
  Artifact `quickstart` call lists the URLs of claude.ai's templates (for example the Whiteboard
  type), and `extract` keeps every one of them. A session that made one deck can list four
  "artifacts", three of which are templates.
- **The labels come from one shared function.** `session_links::preview` (`:264`) builds the
  `artifact <8 chars>` label, and `SessionLink::label` (`:45`) returns just `"artifact"`, which
  is what Ctrl+K shows when a search matches an artifact (`crates/hangar-core/src/palette.rs:81`).
  Both clients call these, so fixing them in hangar-core fixes both windows.

### What the transcript holds for an Artifact call

Read from real transcripts under `~/.claude/projects/` (shape only). The `tool_use` block has
`name: "Artifact"` and an `input` with `action` (`publish`, `read`, `quickstart`, ...),
`file_path`, `url` on a republish, `title` on a create from a template, `description` and
`icon`. The line that carries the tool's answer has a structured `toolUseResult` object:

| Field | Example | Use |
| ----- | ------- | --- |
| `url` | `https://claude.ai/artifact/K6YX...` | The link, and the key of the record |
| `title` | `LaPotra palettes` | The readable name |
| `path` | `/home/alex/code/canchas/docs/brand/palettes.html` | The local file to show |
| `served_at` | `project/Colors.dc.html` | The file's path inside a multi-file artifact |
| `version` | `1795240315-4ac8` | Tells a republish apart, so the viewer can refresh |
| `type` | `{ url, release }` when made from a template | Marks a typed artifact |
| `icon` | `palette` | A word, not a glyph; not used |

A `quickstart` result has no `url` or `title` field of its own, only prose that mentions
template URLs, which is how the noise above gets in.

## 1. Artifacts viewer

### Where the content comes from

The content is the local file named by `toolUseResult.path`. claude.ai needs the user's login,
so Hangar never downloads the page. The file can be gone: scratchpad folders are cleaned, and a
transcript written on Linux names a Linux path. So:

- hangard copies each artifact file into its state folder, as
  `artifacts/<artifact id>/<version>.<ext>`, at the moment its scan meets the tool result, with
  the 16 MB limit the Artifact tool itself has. A cleaned scratchpad then loses nothing.
- Sessions also publish through the claude-artifacts server, whose tools
  (`mcp__claude-artifacts__publish_files`, `publish_version`, `create_from_type`,
  `edit_version`) answer with their JSON as the result's text and name no file: the files are in
  the call's input. The scan remembers each publish call (its `tool_use` id and the byte where
  its line starts) until its result comes, possibly on a later read, then reads the call's line
  again and joins the two: the result gives the address, title and version; the input gives
  `files[]` (`as` and `path`) or, for `publish_version`, the whole page in `content`, which
  hangard writes as the copy (`artifacts::write_copy`).
- For a multi-file artifact, hangard copies every listed file at its served path (`as`), so the
  page finds its pictures, styles, scripts and videos. One file over 16 MB, or past 64 MB for the
  whole artifact, is left out. A republish lists only what it changed, so the files of the
  earlier version it did not list are kept.
- An artifact one session only mentions by its address (a memory note, a link in a message) is
  completed with what another session knows of it: its title, description and copy
  (`artifacts::Store::shared`, used for every session's detail).
- When no copy exists anywhere, the viewer opens the claude.ai page itself in `hangar-view`
  (`--url`), with a webview profile kept under Hangar's state folder, `webview/claude`, so the
  user signs in to claude.ai once and stays signed in. The tab says so and keeps "Abrir en
  claude.ai" and "Copiar enlace".
- A typed artifact shows its source and its own files, and "Formateado" is replaced by "Abrir en
  claude.ai", because the template's scripts live only there.

The client asks for the bytes with a new `CodeRequest::Artifact { session, url, version }`
answered with `CodeAnswer::Text`, next to `CodeRequest::Read`
(`crates/hangar-proto/src/code.rs:184`). A new request, rather than `Read` with an absolute
path, lets hangard serve only files it recorded for that session; `Read` accepts any absolute
path, which is too wide for a page that came from a transcript.

### Where it opens

An artifact opens as a tab in the session's pane, like a file tab, with the title as the tab
label and the URL as its tooltip. It opens from the hover card's link chip, from the Contexto
panel, from Ctrl+K, and from a link in chat mode. Ctrl+click keeps "open in the browser", as
everywhere else in Hangar (`docs/terminal-experience.md`, decision in L53).

The tab's header has a two-way switch, "Formateado | Código", remembered per artifact, plus
"Abrir en claude.ai", "Copiar enlace" and "Mostrar el archivo" (opens the folder). Markdown and
HTML start on "Formateado"; any other file type has only "Código".

### Markdown formatted

Rendered inside hangar-next with `hangar_chat::md::blocks` and the existing `blocks_view`
(`crates/hangar-next/src/app/chat.rs:1416`), the same renderer the conversation uses. iced 0.14
also ships a `markdown` widget, but a second renderer would draw the same text two ways in one
window, and `blocks_view` already handles code blocks, tables and path links.

### HTML formatted: the choice

| Option | Fidelity | Windows | Linux | Safety | Cost |
| ------ | -------- | ------- | ----- | ------ | ---- |
| A. System webview through `wry`, in a helper process | Full: CSS, SVG, scripts, charts | WebView2, present on Windows 11 | WebKitGTK 4.1, which needs a GTK main loop | Page runs in the engine's sandbox; no bridge unless we add one | One new binary; WebKitGTK as a Linux dependency |
| B. Native HTML-to-iced subset | Low: headings, paragraphs, lists, tables; no CSS layout, no scripts | Same code | Same code | Nothing runs | Large to write, and every artifact looks wrong |
| C. Open the local copy in the default browser | Full | Works | Works | Browser sandbox | Nothing to build, but it leaves Hangar |

**Recommendation: A, with C as the fallback.** Artifacts are designed pages (palettes, charts,
dashboards); a subset renderer cannot show them, so B fails the request. A runs as a separate
small binary, `hangar-view`, started by hangar-next with the copied file's path and a window
title. A separate process is what makes it work on both systems and keeps it safe:

- **Linux.** wry on Linux embeds WebKitGTK inside a GTK window and needs GTK's main loop, which
  iced's winit loop does not run. In its own process, `hangar-view` runs GTK's loop on Linux
  and winit (or `tao`) on Windows, and hangar-next never links GTK.
- **Isolation.** A page that hangs or crashes its engine takes down `hangar-view`, not the
  window that holds every terminal.
- **No bridge.** `hangar-view` registers no IPC handler, so a page's scripts have no function
  to call into Hangar. A copy is served from a custom scheme that answers only for files under
  its own folder, with their content type and byte ranges (a video needs them to play and
  seek); any other link opens in the system browser and the view stays put. Devtools stay off
  in release builds. New windows (`window.open`) are refused.
- **The claude.ai page** (`hangar-view --url`, only `https://claude.ai` addresses) follows web
  pages and their pop-ups, which claude.ai's sign-in needs, and nothing else.
- **Profile folders.** Each kind of window keeps its WebView2 or WebKitGTK profile under Hangar's
  state folder, `webview/pages` for copies and `webview/claude` for claude.ai, never beside the
  program, where it was lost or locked when Hangar was replaced. When a folder cannot be used
  (another window holds it with other settings), the window takes a folder of its own for that
  run instead of failing.
- **Fallback.** When the engine is missing (no WebView2 runtime, no WebKitGTK) or `hangar-view`
  fails to start, "Formateado" opens the copy in the default browser and says so in one line.

The window of `hangar-view` floats beside Hangar; the tab inside Hangar keeps the source view
and the buttons, and "Formateado" focuses the helper window. Embedding the webview inside the
iced window (as a child window on Windows) is left for later: it ties the webview's position
to iced's layout and is the part most likely to break with a toolkit upgrade.

### Source view

"Código" shows the file in hangar-editor (`crates/hangar-editor`) with tree-sitter
highlighting (HTML is already a grammar there, `crates/hangar-editor/Cargo.toml:22`), find
(Ctrl+F) and copy, read-only. hangar-editor has no read-only mode today; T34 adds one (edits,
paste and undo refused, cursor and selection kept). Editing the copy would not change the
published artifact, so read-only avoids a false promise.

### The artifacts list

The Contexto panel gets an "Artifacts" section (one row per artifact: icon, title, how long ago
it was last published, "Abrir"), above "Links". Each row says what the artifact is about under
its title, and the pointer on it shows the whole title and description: the publish call's
`description`, else the copy's `<meta name="description">`, first heading or first paragraph,
read once by hangard into `LinkInfo::description`. Ctrl+K finds artifacts by title too, as rows of
kind "artifact" that open the viewer. A media panel (T14) can later list them with images.

## 2. Readable link names

### The rule

Every link shows a **label** of the form `<icon> <name>`, cut to 40 characters with an ellipsis,
and keeps its full address reachable. The name is chosen from the first source that has one:

| Kind | 1st source | 2nd source | Fallback |
| ---- | ---------- | ---------- | -------- |
| Claude artifact | the newest title a tool gave: `toolUseResult.title`, the claude-artifacts publish result or input, `get_artifact`, `read_artifact`, `list_artifacts` | text of a Markdown link; then the copy's `<title>`; then another session's title for the same address; then the file name | "Artifact sin título" |
| GitHub pull request | the daemon's `PrStatus.title` for the session's PR (`crates/hangar-core/src/pr.rs:261`) | `gh pr view --json title,state` run by hangard, cached by URL | `#4021 · owner/repo` |
| GitHub issue (new kind) | `gh issue view --json title,state`, cached | text of a Markdown link | `#12 · owner/repo` |
| Jira ticket | text of a Markdown link around the URL in an assistant message; in any other line, only a link text that starts with the key | `FS-107 · Title` written by the assistant | the key, `FS-107` |
| Linear ticket | text of a Markdown link | none | the key |
| Plain URL | text of a Markdown link | none | host plus first path part, `docs.rs/iced` |
| Local file | file name, then parent folder in secondary text | none | none |

A PR or issue label starts with the number: `#4021 · Fix the order total`. A ticket label
starts with the key: `FS-107 · Migrar validación de permisos`. The number or key stays first
because it is what the user types in Ctrl+K and what he says out loud.

"Text of a Markdown link" means the `[text](url)` around the URL in an assistant message. Agents
in this setup are told to write a ticket's key and title as the link text, so this gives a
title for Jira and Linear without logging in to either. A text equal to the URL or to the bare
key adds nothing and is ignored.

Hangar does not download arbitrary pages for their `<title>`: it would send every URL in a
transcript to the network, including private ones. That stays off unless the user asks for it
(later, opt-in per host).

### Icons

One glyph per kind, drawn in the `SYMBOLS` font, in `text.tertiary` so the name reads first:
artifact `◆`, pull request the state dot already used by the PR pill (`●` open, `○` draft) in
the state's color, issue `◎`, Jira and Linear `▣`, plain URL `↗`, local file `▤`. T34 checks that
each glyph exists in the bundled font on both systems before using it; T26 already found a
glyph (⏭️) that the GTK window draws as an empty box.

### Keeping the full address reachable

- The tooltip (500 ms, `hover_tip` in `crates/hangar-next/src/app/shell.rs:25`) shows the full
  title on line one and the full URL on line two.
- A right-click on any link offers "Abrir", "Abrir en el navegador", "Copiar enlace" and, for a
  PR or ticket, "Copiar clave" (`#4021`, `FS-107`).
- The Contexto panel shows the host or repository under each label in small secondary text, so
  two links with the same title can be told apart without hovering.

### Where the names are stored

`LinkRecord` gains `info: BTreeMap<String, LinkInfo>`, keyed by the canonical URL, with
`#[serde(default, skip_serializing_if = "BTreeMap::is_empty")]`. `LinkInfo` holds `title`,
where it came from (`artifact`, `markdown`, `gh`), and for artifacts `path`, `version`,
`served_at` and whether it is typed. `found` and `attached` stay lists of URLs, so the search,
`remember` and `matches` are untouched. `session_links::preview` and `SessionLink::label` take
the record and return the new labels; both clients pick them up.

This changes a persisted format and what the GTK window sends back in `Update { links }`
(risk items 1 and 3 in the task file): a GTK window built before T34 would send a record
without `info` and erase the titles. T34 makes hangard keep `info` when an `Update` carries
none, and stops the GTK window's own scan whenever it is attached to hangard, so only one
scanner writes `found`.

### The scan, corrected

hangard runs `session_links::scan` next to its footer read (`daemon.rs:1264`), on the same
schedule. For lines that contain `claude.ai/artifact`, the scan parses the JSON once:

- an Artifact tool result adds its `url` with `title`, `path`, `version`, `served_at`, `type`,
  and triggers the copy described in section 1;
- URLs that appear only inside a `quickstart` result, or as `type.url` or `type_url`, are not
  kept, which removes the template noise;
- an assistant or user message keeps today's behavior (every recognised URL), and also records
  the Markdown link text for each one.

Lines without `claude.ai/artifact` keep today's cheap text search; only artifact lines are
parsed as JSON.

## 3. Audit of every place that shows context

Priority: **M** must-have before the user moves to hangar-next, **S** should-have, **L** later.
The GTK window (`src/`) is the one the user is leaving, so its rows are mostly L, except where
the fix is in shared code and lands in both. "Already planned" names the document that owns the
work, so it is not repeated here.

Two limits apply to every row:

- **iced 0.14 has no screen-reader support.** `Cargo.lock` has no `accesskit`, so Narrator and
  Orca see hangar-next as one blank window. The GTK window exposes its widgets to AT-SPI, but it
  sets no accessible name anywhere (no `update_property` or `AccessibleRole` in `src/`), so
  icon-only buttons are announced as "×" or "●".
- **iced 0.14 buttons take no keyboard focus.** `iced_widget-0.14.2/src/button.rs` has no focus
  handling; only `text_input` does. Tab cannot reach a button, so every action needs a key of
  its own (the leader key of `docs/client-improvements.md` section 4) or a keyboard-driven list.

What hangar-next does about the second limit (2026-11-28): `F6` puts the keyboard on the
session list, where `Tab`, `Shift+Tab` and the arrows move a ring from card to card and `Enter`
opens one; `m` or `Shift+F10` opens the card's menu with its first entry ringed, and the arrows,
`Tab` and `Enter` walk and run it. Dialogs already confirm with `Enter` and cancel with `Esc`.
The card's "×" has the tooltip "Cerrar la sesión (Ctrl+Shift+W)", "Clic otra vez para cerrar la
sesión" once armed (G6), and the session header's path shows the whole path in its tooltip
(G10). A screen reader still sees nothing: that waits for iced.

### hangar-next

| # | Where | What it shows | Problem | Improvement | Test idea | P |
| - | ----- | ------------- | ------- | ----------- | --------- | - |
| N1 | Hover card "Links", `app/sidebar.rs:758` | `artifact 8v511z0b`, `PR #4021`, `FS-519` as chips in a row that scrolls sideways with a 3 px bar | Bare ids; links past the width are hidden behind a scrollbar nobody sees | Labels by section 2; wrap the chips onto two rows, then "+N más" that opens the Contexto panel | `iced_test`: a card with an artifact titled "LaPotra palettes" shows that text and no `artifact ` prefix | M |
| N2 | Contexto "Links", `app/panel.rs:59` | Each link's whole URL as the button text, one line, cut by the panel edge; tooltip repeats the URL | Unreadable and cut | Label plus a host line; artifacts move to their own section with "Abrir" | `iced_test`: no button text starts with `https://` | M |
| N3 | Ctrl+K link match, `crates/hangar-core/src/palette.rs:81`, shown by `app/overlays.rs` | `artifact · <session>` for any artifact | Every artifact match looks the same | `matched_link` returns the readable label; artifacts also searchable by title | Unit test in `palette.rs`: searching "palettes" finds the session and the label holds the title | M |
| N4 | Hover card "Abrir", `app/sidebar.rs:771` | PR, ticket and repository buttons from `links::links` | The PR and the ticket appear twice, once here and once in "Links", with two label styles; the panel dedups (`context.rs:85`), the card does not | One list: "Abrir" (PR, ticket, repo) first, then the other links without the ones already shown | `iced_test`: a card whose PR is also in its transcript shows one PR button | S |
| N5 | PR pill on the card, `app/sidebar.rs` `pr_pill` | `● #4021 ✓`; tooltip `PR #4021 abierto · CI pasó` | No PR title anywhere on the card; the click opens the browser without saying so | Tooltip: `#4021 · <title>`, state and checks, then "Clic: abrir en el navegador"; the failing check's name when CI failed | `iced_test` hover: tooltip text holds the title | S |
| N6 | Server chip on the card, `app/sidebar.rs` `server_chip` | `● run-51.app.runway`; tooltip `… contesta` | Not clickable on the card, URL not shown | Make it a button that opens the route URL; tooltip shows the URL | `iced_test`: clicking the chip emits `OpenUrl` with the route | S |
| N7 | Card `📍` line, `app/sidebar.rs` card body | First line of the Estado text, clipped | The rest is only in the hover card, which needs the pointer | Tooltip with the whole Estado line after 500 ms | `iced_test` hover: tooltip holds the full text | S |
| N8 | Card state glyph, `app/sidebar.rs:298` | Colored glyph, state name in the tooltip | Already redundant with the card's status words; fine for sight | None now; name it in the accessibility tree when iced has one | none | L |
| N9 | Hover card opening, `app/sidebar.rs:384` | Opens only when the pointer rests on the status line | No keyboard path at all (the GTK window has none either) | A leader key opens the hover card of the selected card and Esc closes it; its chips get number keys 1-9 | `iced_test`: select a card, press the key, the card appears; press 1, `OpenUrl` fires | S |
| N10 | Hover card header, `app/sidebar.rs:690` | `project · estado`, then the folder path in full | A long path wraps over three lines | Cut the path in the middle (`~/code/…/wt-1112`), full path in the tooltip and "Copiar ruta" in the right-click menu | Unit test of the middle cut | L |
| N11 | Status bar counts, `app/shell.rs:626` | `● 3 trabajando`, `◉ 1 te necesita`… | Look like controls but do nothing | Clicking a count turns on that state filter; tooltip says so. Done: `ui_tests_picks.rs` | `iced_test`: click "te necesita", the list shows only those | L |
| N12 | Connection label, `app/shell.rs:668` | `● 12 ms`, `hangard desconectado · intento 3` | none seen | none | none | none |
| N13 | Bell popover, `app/dialogs.rs:394` | State dot, summary cut to one line, `project · hace 5 min`; unread in bold | Unread marked by weight only; summary has no full text | A small unread dot before the summary; tooltip with the whole summary | `iced_test`: an unread entry has the dot, a read one does not | S |
| N14 | Chat header usage chips, `app/chat.rs:1022` | Model, context, usage chips; `sin barra de estado` with a tooltip | Context shows a number with no sense of how close to the limit | Color the context chip at 70% and 90% (secondary, needs, danger); tooltip with the tokens used and the limit | Unit test of the thresholds | L |
| N15 | Background strip, `app/chat.rs:1765` | `● agent`, `▶ npm test · corriendo` | Running vs finished told by glyph only | Already readable through the words "corriendo"/"terminó" for commands; add "trabajando"/"terminó" for agents | Unit test of the label | L |
| N16 | Links in chat mode, `crates/hangar-next/src/chat/markup.rs:117` | Link text from the message | Artifact links open the browser | A claude.ai artifact link opens the viewer; Ctrl+click keeps the browser | `iced_test`: clicking an artifact link opens a viewer tab | M |
| N17 | Tooltip delay | `hover_tip` waits 500 ms, used in about 40 places | Bug 9 of `docs/client-bugs.md` | Already planned there (T5c-1) | there | none |

### GTK window

| # | Where | What it shows | Problem | Improvement | P |
| - | ----- | ------------- | ------- | ----------- | - |
| G1 | Hover card "Links", `src/app.rs:2211` (`links_row`) | Same labels as N1, URL in the tooltip | Same as N1 | Fixed by the shared `session_links::preview` change, no GTK code | M (free) |
| G2 | Ctrl+K link match, `src/app.rs:2332` | `matched_link` label | Same as N3 | Fixed by the shared change | M (free) |
| G3 | Hover card "Abrir", `src/app.rs:6162` | Same PR and ticket as "Links", built by `links::links` | Same as N4 | Same single list | L |
| G4 | Hover card opening, `src/app.rs:5961` | Opens after 450 ms on the age label; `set_autohide(false)`, no focus moves in | No keyboard path; the age label gives no hint that it opens anything | Leave; hangar-next gets the key (N9) | L |
| G5 | Card state dot, `src/app.rs:5821` | `●`, `◉`, `○`, `⏸`; "dormida…" and "la shell terminó" only in the tooltip | Sleeping and exited are tooltip-only | Leave; hangar-next shows them as words on the card (check during T34) | L |
| G6 | Card close "×", `src/app.rs:5854` | `×`, then `¿cerrar?` | No tooltip, announced as "×" | `set_tooltip_text("Cerrar la sesión")` and an accessible label | L |
| G7 | Faint text color, `src/app.rs:137` | `#7c7f8c` on `#1b1c21` at 0.85em | About 4.3:1, under the 4.5:1 that small text needs | Lighten to about `#8a8d99`; check hangar-next's `text.tertiary` against the same rule | L (S for hangar-next, see below) |
| G8 | Bell entries, `src/app.rs:5480` | Unread by CSS class only | Same as N13 | Leave | L |
| G9 | `📍 Estado` on cards | Not shown on cards or the hover card, only in chat | hangar-next already shows it | Leave | L |
| G10 | Header path, `src/app.rs:4303` | Path cut from the start at 34 characters, no tooltip | The full path is unreachable | Full path as tooltip | L |
| G11 | Asleep notice, `src/pane.rs:16` | Dim text written into the terminal | Dim, and it is terminal output, not a label | Leave; hangar-next draws it as a label over the pane | L |

One check that belongs to hangar-next even though G7 found it: T34 measures the contrast of
`text.tertiary` and `text.disabled` from `crates/hangar-next/src/tokens.rs` against `bg.panel`
and `bg.base`, and raises any small-text pair under 4.5:1 (S).

### Must-have list

1. hangard scans transcripts for links, the GTK window stops scanning when attached, and
   template URLs are no longer kept.
2. Link titles in the record (`LinkInfo`), with artifact titles from the tool result, PR titles
   from `gh`, and Markdown link text for the rest.
3. Readable labels everywhere a link shows: hover card (N1, G1), Contexto panel (N2), Ctrl+K
   (N3, G2).
4. The artifacts viewer: tab with "Formateado | Código", Markdown through `blocks_view`, HTML
   through `hangar-view` with the browser as fallback, source in read-only hangar-editor, local
   copies kept by hangard, opened from the hover card, the panel, Ctrl+K and chat links (N16).

## 4. Task breakdown for T34

T34 starts after the current hangar-next writer (T5c-1) finishes, because it edits the same
files. Each piece has its code, tests and help text together.

| Piece | What | Files |
| ----- | ---- | ----- |
| T34a | `LinkInfo` in `LinkRecord`; scan parses artifact tool results, keeps Markdown link text, drops template URLs; `preview` and `label` return readable labels; GitHub issue kind | `crates/hangar-core/src/config.rs`, `crates/hangar-core/src/session_links.rs`, `crates/hangar-core/src/palette.rs` |
| T34b | hangard runs the scan, copies artifact files into `artifacts/<id>/<version>`, keeps `info` when an `Update` carries none, looks up PR and issue titles with `gh` (cached, through the account of the worktree like today's PR lookups); `CodeRequest::Artifact` | `crates/hangard/src/daemon.rs`, `crates/hangard/src/server.rs`, `crates/hangard/src/files.rs`, `crates/hangar-proto/src/code.rs`, `crates/hangar-client/src/lib.rs` |
| T34c | GTK window stops its own scan when attached to hangard | `src/app.rs` (`rescan_links`) |
| T34d | `hangar-view` binary: wry window, no IPC, navigation limited to the artifact folder, external links to the browser, missing-engine exit code the client reads | new `crates/hangar-view/`, workspace `Cargo.toml` |
| T34e | Viewer tab in hangar-next: "Formateado | Código", Markdown through `blocks_view`, HTML through `hangar-view` or the browser, source in hangar-editor with a new read-only mode, buttons "Abrir en claude.ai", "Copiar enlace", "Mostrar el archivo" | `crates/hangar-editor/src/editor.rs`, `crates/hangar-next/src/app/shell.rs`, `crates/hangar-next/src/app.rs`, new `crates/hangar-next/src/artifact.rs` |
| T34f | Readable links in the client: hover card (N1, N4, N9), Contexto panel with the "Artifacts" section (N2), chat links (N16), right-click "Copiar enlace", icons | `crates/hangar-next/src/app/sidebar.rs`, `crates/hangar-next/src/app/panel.rs`, `crates/hangar-next/src/context.rs`, `crates/hangar-next/src/chat/markup.rs`, `crates/hangar-next/src/app/chat.rs` |
| T34g | Should-haves: PR pill tooltip (N5), clickable server chip (N6), Estado tooltip (N7), bell unread dot (N13), contrast check of `tokens.rs` | `crates/hangar-next/src/app/sidebar.rs`, `crates/hangar-next/src/app/dialogs.rs`, `crates/hangar-next/src/tokens.rs` |

T34a and T34b change a persisted format and what clients send (risk items 1 and 3), so they go
in their own commit with a test that an `Update` without `info` keeps the stored titles, and a
test that a config written before T34 still loads. T34d adds a dependency (`wry`) and a binary
to install (risk item 5); T19's installer and `docs/linux.md` need WebKitGTK 4.1 listed. The
`hangar link` help and README say that artifact links now open inside Hangar.

Tests prefer iced's headless simulator (`iced_test`, already a dev dependency of hangar-next)
for every row above that has a view; the scan and labels are plain unit tests in hangar-core,
fed with trimmed real transcript lines (paths and ids replaced).

## Open questions

1. Should the formatted HTML view run the page's scripts? Recommended yes, since charts and
   interactive artifacts need them, with no bridge into Hangar and navigation limited to the
   artifact's folder. The alternative is scripts off by default with a per-artifact "Permitir
   scripts" switch, which is safer for pages from unknown sources but shows many artifacts
   broken.

## What T34 built, and how it differs from the plan above

- **Titles live in `links.json`, not in `LinkRecord`.** `LinkInfo` is defined in
  `hangar_core::session_links` and kept by hangard in `<state>/links.json`
  (`hangar_core::artifacts::Store`), with its own read offset per transcript. Clients get it in
  `SessionDetail.links`. A window built before T34 sends `Update { links }` with the whole
  record; since the titles are not in that record, it cannot erase them, and `config.json`
  written before T34 reads unchanged. The e2e test
  `link_titles_survive_a_window_that_saves_an_older_record_and_artifacts_are_served` pins it.
- **The viewer is a tab of the pane it opened in**, after the worktree's terminals (`◆` and
  the artifact's name). A terminal's tab puts the terminal in front and keeps the viewer's tab;
  its `×`, a middle click, `Ctrl+W` or `Esc` while it is in front close it. Only when no pane
  shows a session is it drawn over the main area. It has the planned header ("Formateado |
  Código", "Abrir en claude.ai", "Copiar enlace", "Mostrar el archivo").
- **"Código" is hangar-editor in read-only mode** (`Editor::set_read_only`): typing, paste,
  cut, undo, replace, rename and save are dropped; moving, selecting, Ctrl+F and copying work.
  It is coloured by the file's type, HTML and Markdown included, on the editor's worker thread.
- **HTML runs in `hangar-view`** (`crates/hangar-view`, `tao` and `wry`), served from a custom
  scheme that answers only for files inside the artifact's copy folder, so a page's scripts run
  but cannot read other local files and have no bridge into Hangar. Links elsewhere open in the
  browser; `window.open` is refused. It exits with code 3 when there is no webview engine, and
  hangar-next then opens the copy in the default browser.
- **Keyboard reach (N9).** In the keyboard session list, `h` opens the selected card's hover
  card and `1`-`9` open its links; the chips show their number.
- **Ctrl+K** lists each titled artifact as its own row (glyph `◆`, kind "artifact") and names
  the link that matched a session with its title, in both windows.
- **GitHub titles and issues.** hangard asks `gh pr view` or `gh issue view` for the title of
  every pull request and issue a session links (`crates/hangard/src/titles.rs`, source `gh`, at
  most four new questions per two-second pass, each URL once per run, every `gh` account tried
  in turn). `github.com/<owner>/<repo>/issues/<n>` is its own kind, glyph `◎`, named
  `#12 · title` like a pull request and never the same link as PR 12.
- **Should-haves.** The PR pill's tooltip is `#4021 · <title>`, its state and checks, the
  failed checks by name and "Clic: abrir en el navegador" (N5); the server chip is a button
  that opens its route, with the URL in its tooltip (N6); the card's `📍` line shows the whole
  Estado in a tooltip (N7); an unread bell entry has a dot before its summary, and the summary
  is whole in a tooltip (N13). Tests: `crates/hangar-next/src/app/ui_tests_cards.rs`.
- **Right-click on a link.** Every link chip of the hover card and every row of the Contexto
  panel opens a menu with "Abrir" ("Ver en Hangar" for an artifact), "Abrir en el navegador",
  "Copiar enlace" and, for a pull request, issue or ticket, "Copiar clave (#4021)".
- **Contrast.** Against `bg.base`, `bg.panel`, `bg.elevated`, `bg.hover` and `bg.selected`,
  `text.secondary` and `text.tertiary` pass 4.5:1 in both themes (dark tertiary 4.79 on
  selected, the lowest); `the_main_text_pairs_meet_wcag_contrast_in_both_themes` in
  `src/tokens.rs` checks it. `text.disabled` does not (about 2.1 to 2.8), so it is kept for
  controls that cannot be used. Seven uses that carry information moved to `text.tertiary`:
  the agent's number on the card (`app/sidebar.rs`), a dead server's dot (`app/panel.rs`),
  the "Ctrl+K" hint and the inactive activity-bar icons (`app/shell.rs`), dimmed Ctrl+K rows
  and the closed-session mark (`app/overlays.rs`), and git-ignored files in the explorer
  (`ide/view.rs`).

## Finding the viewer: the Artifacts tab and the Markdown preview

Until this round the viewer opened only from a link chip, so it was easy to miss ("no veo la
opcion para leer markdown o poder leer los artifacts"). Now every place a session's work
shows leads to it:

- **Documents are collected too.** hangard keeps, next to the artifacts, each Markdown or
  HTML file the session wrote (a `Write`, `Edit` or `MultiEdit` of a `.md`, `.markdown`,
  `.html` or `.htm`) or linked from an assistant message (`[text](/abs/path.md)`), as a
  `LinkInfo` with source `file`: its path as `url` and `path`, and as title its first
  `# heading`, its `<title>`, or the link's text (`hangar_core::session_links::read_line`).
  `links.json` entries now carry `scan: 2`; one read by an older scan reads its transcript
  again from the start, once, so sessions from before this change list their documents.
  `session_links::documents` gives a session's artifacts, then its documents, newest first.
- **The Artifacts tab** (`panes::View::Artifacts`, the code view's `Page::Artifacts`, drawn by
  `artifacts/list.rs`) lists them in two groups with their names and where they live. It
  opens from the activity bar, the session header (both a document icon), `Ctrl+. a`,
  Ctrl+K ("Artifacts de esta sesión") and the code view's palette. With nothing to list it
  says how artifacts and documents appear.
- **Ctrl+K** lists each document as its own row (kind "documento"), found by its title.
- **The conversation's right rail** has an "Artifacts" section above "Enlaces" (which no
  longer repeats the artifacts) with up to 12 rows and "Ver todos en su pestaña".
- **A document opens in the viewer** as a tab, formatted, with "Código", "Abrir en el
  editor" (the file in the code view), "Copiar ruta" and "Mostrar el archivo". A `.md` or
  `.html` path in the conversation, or in its media panel, opens there; a path with a line
  number still goes to the editor at that line.
- **"Vista previa" in the code view** (`artifacts/preview.rs`): the bar above a Markdown file
  has the button, and `Ctrl+Shift+V` toggles it, as in VS Code. The file is drawn by the
  conversation's renderer beside the source ("Al lado") or in its place ("En lugar del
  código"), and follows unsaved edits by the buffer's version. On an HTML file it opens the
  viewer, whose formatted view is `hangar-view`.

Tests: `crates/hangar-next/src/app/ui_tests_artifacts.rs`, one per entry point; pictures with
`HANGAR_SNAPSHOTS=<folder> cargo test -p hangar-next snapshots_of_the_artifacts -- --ignored`.

### Placeholder links

Examples in instructions and templates write links that point nowhere: `#0`, `FS-000`,
`https://miempresa.atlassian.net/browse/JIRA-123`. `session_links::parse` refuses them, so they
are neither kept nor listed: a pull request or issue number made of zeros, a ticket number made
of zeros, and any ticket on a Jira site whose first name is an example company (`example`,
`miempresa`, `your-domain`, `mycompany` and the others in `EXAMPLE_HOSTS`). An artifact address
cut short with `...` or `…` is not kept either. Real links with zeros inside their number
(`#100`, `FS-1007`) are kept.

## Every row says what it is

The user opened the "Artifacts y documentos" page and could not tell what anything was: a
document showed only its folder, a long scratchpad path, and a pull request only its number
and repository. Now each row has its name and one line under it, and the pointer on it shows
everything (`session_links::Label::details`, `session_links::Document`, `hangar_core::link_details`):

| Row | Name | Line under it | Tooltip adds |
| --- | ---- | ------------- | ------------ |
| Artifact | its title, and on the right "publicada 1 dic 14:05" or "actualizada …" | its kind ("Página HTML", "Markdown", "Plantilla de claude.ai") and what it is about | where it lives, the address |
| Document | its own first `# heading` or `<title>` | its file name and first paragraph (or meta description) | the whole path |
| Pull request or issue | `#4021 · title` | its state (abierto, borrador, integrado, cerrado), its checks ("1 check falla", "3 checks en curso", "12 checks bien"), the repository | the failing checks by name |
| Jira or Linear ticket | `FS-107 · title` | its status when a tool result in the transcript showed it, the site | the address |

A description that only repeats the title is not shown. A title from `gh` or from a Jira or
Linear tool result is not replaced by the text of a Markdown link (`session_links::merge`).
Plain web links are not collected, so no row shows them; their pages are never downloaded for a
title.

The Contexto panel draws its links with `link_row`, so it shows these lines. The "Enlaces"
section of the conversation's rail (`app/chat_side.rs`) draws its own rows from `Label::place`
and does not show `Label::details` yet.
