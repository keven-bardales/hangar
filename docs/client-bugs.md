# Interaction bugs in hangar-next compared with the GTK window

> The GTK window this document compares against was removed on 2026-12-02 (`docs/decisions.md`,
> "The GTK window is removed; hangar-next is the app"). What it says about that window is history.

Found by reading the code of both clients on 2026-11-28 (task D1), plus the bugs the user hit
in the preview. Each one is fixed with a test, preferably through iced's headless simulator, and
then checked off. Line numbers are from that day and drift; search for the named function.

## Reported by the user in the preview

- [x] Popovers (Opciones, project filter, views, bell, menus) do not close on an outside click.
- [x] The project list is too narrow: names are cut, and its search and scroll do not cooperate.
- [x] Pasting images and attaching files must work as in the GTK window, on Windows and Linux.
  A picture on the clipboard is saved and its path typed (chat mode attaches it); files copied
  in Explorer or a Linux file manager (`text/uri-list` through `wl-paste` or `xclip`) are typed
  or attached. Tested in `a_pasted_picture_types_its_path_into_the_terminal_and_never_sends_it`
  and `file_uris`; the Linux readers were not run on Linux.
- [x] Touchpad scroll at a shell prompt walks the shell history instead of scrolling.
- [x] hangar-next ignores `HANGAR_PROFILE` and does not say which endpoint it tried.
- [x] "el scroll en la terminal aun no funciona": every wheel notch and touchpad event scrolls
  Claude Code's normal screen and reaches its fullscreen mode as wheel reports
  (`crates/hangar-next/src/terminal/widget_tests.rs`, driving the real widget across frames).
- [x] "el autocopypaste ... el de claude": Claude Code's OSC 52 copy reaches the clipboard from
  the session typed into (same file).
- [x] "selecciono un texto y lo borro de un solo": press, drag with the button held and release
  reach Claude Code as SGR reports, and Backspace follows. Found on the way and fixed: the
  widget tree changed shape when the link tooltip, the scrolled-up badge or the cursor
  appeared, which dropped the canvas's state (Ctrl+click after the tooltip became a plain
  click); a drag past the edge scrolled instead of reporting; a release outside the window
  was reported at the top left cell.

## Found by the audit, most annoying first

- [x] 1. While the hover card is open, typing goes to the previewed session (`typing_target`
  ignores focus; GTK `typing_pane` checks `has_focus()`, `src/app.rs:6333`). Esc is swallowed.
  Fix: a "preview has the keyboard" flag set by clicking the preview; let Esc through otherwise.
- [x] 2. The wheel over a pane moves keyboard focus to it (`mouse()` sets focus for every event).
  GTK moves focus only on a button press (`src/terminal/own.rs:1005`).
- [x] 3. In chat mode the first key typed while the box is unfocused is lost. Insert it after
  focusing.
- [x] 4. The hover card's reply draft is lost when the pointer leaves; GTK keeps the card while
  the reply box has text or focus (`src/app.rs:6346`).
- [x] 5. The sidebar is fixed at 370 px; GTK has a draggable `gtk::Paned`. Add a drag handle, save
  the width, use it for the hover card position too.
- [x] 6. Pasting files copied in Explorer (CF_HDROP) does nothing; type their paths, or attach them
  in chat mode.
- [x] 7. Dragging a selection past the top or bottom scrolls but does not extend the selection.
- [x] 8. Popovers are placed with fixed numbers (hover card y clamped to 40..400, menus at
  y <= 420); clamp to the window size. `fit_popover` pushes the hover card and every menu
  (card, tab, "+", terminal) inside the window by their size.
- [x] 9. Tooltips show instantly (iced's default delay is zero); use a 500 ms delay everywhere.
  `every_tooltip_waits_half_a_second` fails on any tooltip built without a delay.
- [x] 10. Programs that ask for mouse reports (vim, htop, lazygit) never get clicks; send
  `keys::mouse` reports when `MOUSE_MODE` is on and Shift is not held.
- [x] 11. The cursor is a solid block in every pane and with the window unfocused; draw hollow when
  unfocused and honor underline and beam shapes. Tested in `terminal_view::cursor_mark`.
- [x] 12. Paste, image paste, file drop and the hover reply neither scroll to the bottom nor clear
  the selection; GTK's `type_bytes` does (`own.rs:751`).
- [x] 13. `HANGAR_SHIFT_ENTER` is ignored; Shift+Enter must use `platform::shift_enter`.
- [x] 14. The leader chord never times out, and a stray `Ctrl+.` turns a later letter into an
  action; cancel after about 1.5 s and on any click. Alt+1..9 now take readline's Alt+digit.
  Fixed: Alt+digit reaches the terminal; it opens a card only from the session list or chat mode,
  and the leader then a digit opens one from anywhere.
- [x] 15. `Ctrl+=` on a Latin American layout (Shift+0) types "0" instead of zooming.
- [x] 16. No copy on select and no middle-click paste. A selection goes to the primary selection
  and the window keeps a copy, which the middle button pastes on Windows, where there is none.
- [x] 17. Focus in/out reports (`ESC [ I`, `ESC [ O`) are not sent when `FOCUS_IN_OUT` is on.
- [x] 18. No scrollbar or "scrolled up" mark, and scrolling moves by whole rows, not pixels. A
  scrollbar in the right padding moves the view on click and drag and marks every find match; a
  touchpad draws the part of a row it has moved.
- [x] 19. A dropped file goes to the focused pane, not the pane under the pointer.
- [x] 20. Backdrops differ: the bell closes on left click only; modals with typed text (rename,
  branch) close on any outside click and lose the text; those should close only on Esc or Cancel.
- [x] 21. Linux: no desktop notifications; the ☕ hold is a `systemd-inhibit sleep infinity` child
  that outlives a crash (GTK's logind fd dies with the process). The hold is moving to the daemon
  (T32). Done: hangard holds the lid; notifications go through `notify-send --wait` with an
  "Abrir" action that raises the window on the session, as Windows toasts do. Not run on Linux.

Also fixed: a path written `~/x` in the conversation opened `<worktree>/~/x`; it opens
`<home>/x` now (`chat::media::resolve`).
- [x] 22. To verify: the list may reorder under an open menu or Opciones; hold the order while any
  menu is open.
- [x] 23. The terminal never requested an input method, so the Win+. emoji panel and IME preedit
  did not work; a canvas cannot ask for one. `crates/hangar-next/src/terminal/ime.rs` wraps the
  terminal with the keyboard, asks for the input method at its cursor on redraw and types the
  committed text into the session.

Missing in both clients, to add: Ctrl+Insert / Shift+Insert, Ctrl+click on links in the terminal,
a terminal right-click menu, and saving the window size and maximized state.

Done in hangar-next (dd28854 and after), each with a test: Ctrl+Insert copies and Shift+Insert pastes, Ctrl+click opens the link under the pointer, the terminal's right-click menu offers "Copiar" and "Pegar", and the window keeps its size, whether it was maximized and the session list's width in `<state>/hangar-next/window.json`.

## Found by the QA pass of T30 (2026-11-28), most noticeable first

Found by `app/ui_tests_fuzz.rs` (thousands of random keys, clicks, drags, wheel turns,
window sizes from 1x1 to 4K, mode switches, sessions coming and going, and odd Unicode in the
terminal, the conversation and the editor) and by looking at the pictures of
`snapshots_of_every_view_at_two_sizes` at 1280x800 and 1920x1080.

- [x] 1. Right-to-left text crashed the window. A terminal printing Hebrew or Arabic
  (`echo שלום`), or a file with it open in the code view, laid the text out against an
  endless width, which put the glyphs at infinity; drawing them overflowed inside the text
  renderer (a panic in a debug build, glyphs drawn nowhere in a release one). Fixed in
  `terminal_view.rs` and `hangar-editor/src/view.rs`; tests
  `right_to_left_output_draws_where_its_cells_are` and
  `right_to_left_text_in_the_editor_draws_where_its_line_is`.
- [x] 2. A session with a very long name froze the window: a name of 9,000 characters (a whole
  pasted prompt) took 22 seconds to lay out in a debug build, and a project name as long took
  15, on every frame. Names and projects are now cut to 200 characters with "…" before any
  card, tab, header or Ctrl+K row draws them (`cards::NAME_MAX`); test
  `cards::tests::a_name_thousands_of_characters_long_is_cut_before_it_is_drawn`.
- [x] 3. "Opciones" runs off the bottom of a 1280x800 window: the popover is 760 px tall from
  y = 78, covers the status bar, and "Quitar la vista y limpiar los filtros" is only reached by
  scrolling. Open Opciones at 1280x800 (`opciones-1280x800-wgpu.png`). Now as tall as the
  window allows, stopping above the status bar; the sections scroll inside it and "Vistas",
  "Guardar la vista actual" and "Quitar la vista…" stay under them, always in reach. Test
  `opciones_fits_a_1280_by_800_window_and_keeps_its_view_actions_in_reach`.
- [x] 4. "Nuevo worktree" with no project configured shows an empty list and nothing that says
  why or what to do (`dialog-new-worktree-*.png`). Ctrl+Shift+N with `repos` empty. Now says
  "Todavía no agregaste ningún repo" with a "+ repo" button; a search with no match says
  "Ningún proyecto coincide". Test
  `nuevo_worktree_with_no_repository_says_so_and_offers_to_add_one`.
- [x] 5. "Nueva sesión" with no repository says "Ningún worktree coincide" before anything was
  typed; it should say there are no repositories yet and point at "+ repo"
  (`dialog-new-session-*.png`). Same empty state as item 4. Test
  `nueva_sesion_with_no_repository_names_the_action_not_a_failed_search`.
- [x] 6. The empty states name buttons that are not there: the list says "Apretá + nueva
  sesión" but the button reads "+ sesión", and the main area says "apretá +" while no tab
  strip, and so no "+", is drawn (`empty-*.png`). The list says "Apretá + sesión"; an empty
  pane names "+ sesión" only while the list is shown, and only keys otherwise. Test
  `the_empty_states_name_only_buttons_that_are_drawn`.
- [x] 7. In the conversation the space before inline code is lost: "Falta correr `cargo
  clippy`." draws as "correr`cargo clippy`." (`chat-long-*.png`). The chip's background was
  padded 5 px sideways, which rich text draws outside the span and so over the space; it is
  1 px now. Test `a_code_chip_leaves_the_space_before_it_visible_and_its_text_as_written`.
- [x] 8. Ctrl+K: a session with no branch reads "hangar ·", with a separator before nothing,
  and the kind label ("sesión", "acción") touches the list's scrollbar (`ctrl-k-*.png`). Empty
  parts are left out (`overlays::joined`) and the list keeps 14 px for its scrollbar. Test
  `ctrl_k_drops_the_separator_of_an_empty_branch_and_keeps_kinds_off_the_scrollbar`.
- [x] 9. Code view: the editor's scrollbar is drawn over the code; long lines run under it at
  the right edge (`code-*.png`). The editor counted its columns from the size it last kept,
  not the canvas it draws on; it counts from the canvas now and the rail is painted under the
  scrollbar. Test `code_stops_before_the_scrollbar_whatever_size_the_editor_last_kept`.
- [x] 10. The hover card of a running session whose screen has not arrived yet is an empty black
  box with a cursor; it could say "Conectando con la sesión…" as the pane does
  (`hover-card-*.png`). Test `the_hover_card_of_a_screen_not_yet_sent_says_it_is_connecting`.
- [x] 11. The sidebar's footer of keys wraps in the middle of an entry ("P pausar · E" then
  "código") at both sizes. Each entry is drawn whole and moves to the next line as a unit
  (`sidebar::SHORTCUTS`). Test `the_footer_of_keys_moves_whole_entries_to_the_next_line`.
- [x] 12. At 1280x800 the chat box's placeholder ("Escribí lo que quieras. / comandos, Ctrl+V pega
  una imagen") wraps to two lines. Now "Escribí lo que quieras · / comandos"; test
  `the_box_says_what_it_takes_like_t3_code` (the simulator cannot see a placeholder, so the
  one line was checked in the 1280x800 picture).
- [x] 13. From the review of T30: at narrow widths the status bar cut "No molestar" at the
  right. Under 1000 px it drops the branch, the words beside the counts and the link's label
  (the dot keeps its color, the words go to its tooltip), and the left side is the one cut.
  Test `a_narrow_window_keeps_no_molestar_whole_in_the_status_bar`.

Not app bugs, found on the way: iced's headless renderer cannot draw wider than 4096 logical
pixels (its textures stop at 8192); every simulator makes its own wgpu renderer, which costs
half a second, and a run that made about 2,000 of them ended in a segfault outside Rust, so the
long run lays out with `ICED_TEST_BACKEND=tiny-skia`; and iced's tooltip overlay is not
reachable from the simulator, so tooltips are checked by reading the code beside each button.
