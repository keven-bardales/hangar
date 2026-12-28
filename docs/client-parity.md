# Client parity checklist

> The GTK window this document compares against was removed on 2026-12-02 (`docs/decisions.md`,
> "The GTK window is removed; hangar-next is the app"). What it says about that window is history.

Every feature a user can see or use in the current GTK window, so a new client can be checked
against it item by item. Nothing on this list may be lost. Interface strings are quoted exactly
as the window shows them, in Spanish.

Each line names its source. Line numbers are those of 2026-11-27, while the session-daemon work
moves GTK-free modules from `src/` to `crates/hangar-core/src/`; search for the quoted string or
the function when a number has drifted. "Windows only" and "Linux only" mark what differs by
platform; everything else is on both.

## Session sidebar: header

- [x] Sidebar title "Sesiones" with a session count beside it (src/app.rs:1127, src/app.rs:1006) Tested: `the_sidebar_header_counts_sessions_and_its_buttons_open_their_dialogs` (`ui_tests_parity.rs`), `cards::the_header_counts_the_cards_the_filters_leave_against_every_session`.
- [x] "+ sesión" button opens the new-session picker; tooltip "Abrir una sesión en un worktree (Ctrl+Shift+T)" (src/app.rs:1115) Tested: `the_sidebar_header_counts_sessions_and_its_buttons_open_their_dialogs` (`ui_tests_parity.rs`); tooltip read in `sidebar.rs`.
- [x] "+ worktree" button opens the quick worktree dialog; tooltip "Crear un worktree eligiendo solo el proyecto (Ctrl+Shift+N)" (src/app.rs:1131) Tested: same test; tooltip read in `sidebar.rs`.
- [x] Panel mode button "⇤" / "⇥" with tooltips "Salir del modo panel (Ctrl+Shift+M)" and its opposite (src/app.rs:996, src/app.rs:3240) Tested: same test (the glyph turns to "⇥" in panel mode) and `a_dragged_list_fits_small_windows_and_panel_mode_keeps_its_width`; tooltips read in `dialogs.rs`, and hangar-next words the entry one "Modo panel: solo la lista, para vivir al lado del editor (Ctrl+Shift+M)".
- [x] Sidebar toggle "☰"; tooltip "Ocultar el panel de sesiones (Ctrl+B)" / "Mostrar el panel de sesiones (Ctrl+B)" (src/app.rs:1001, src/app.rs:3263) Tested: same test (a click hides the list); tooltips read in `dialogs.rs`.
- [x] Notification bell "🔔", shown only when there is something, with the unread count "🔔 N" (src/app.rs:1008, src/app.rs:5092) Tested: `the_bell_shows_only_with_news_and_its_list_reads_clears_and_goes_there` (`ui_tests_parity.rs`).
- [x] Lid switch "☕" toggle; tooltips LID_OFF_TIP / LID_ON_TIP; error tooltip "No se pudo activar: ..." (src/app.rs:1012, src/app.rs:78, src/app.rs:3016) Tested: `the_lid_switch_asks_the_daemon` (`ui_tests_parity.rs`); tooltips and the error tooltip read in `dialogs.rs`.
- [x] Lid switch on Linux holds a systemd-logind `handle-lid-switch` inhibitor, always off at start, ends with the process (Linux only) (src/awake.rs:3) hangar-next asks hangard, which holds it (T32). Not run on Linux in this round.
- [x] Lid switch on Windows prevents sleep from inactivity only, and its tooltip says closing the lid still follows Windows power options (Windows only) (src/app.rs:83, src/awake.rs:7)
- [x] Footer label listing the main shortcuts ("Ctrl+K buscar en todo · F1 abrir archivo · F12 ir a la definición ...") (src/app.rs:1188) Tested: `the_sidebar_header_counts_sessions_and_its_buttons_open_their_dialogs`; hangar-next dropped the footer on 2026-11-29 so the session list gets the room; Ctrl+K lists the actions.

## Session sidebar: cards

- [x] One card per session, left edge coloured by state (src/app.rs:5462)
- [x] State dot with shape and colour: "●" trabajando, "◉" te necesita, "○" listo, "⏸" en pausa (crates/hangar-core/src/status.rs:34)
- [x] Dot tooltip names the state, and "<estado> · la shell terminó" when the shell ended (src/app.rs:5474)
- [x] Te necesita dot pulses and its card is tinted; trabajando breathes; listo and en pausa sit still (docs/ui.md:189) In hangar-next the dot dims every other second (`dot_alpha`), so the window does not redraw at 60 frames a second for it.
- [x] State has hysteresis and never blinks; typing a prompt does not change it, sending it does (docs/ui.md:191, README.md:385) Decided in hangard and hangar-core, which both clients read.
- [x] Title on its own row, wrapped to two lines, never truncated (src/app.rs:5485)
- [x] Session name: custom name, else the title Claude Code sets, else "claude" (README.md:466)
- [x] Agent glyph with tooltip: "✳" Claude Code, "⬢" Codex, "✦" Gemini, "◈" OpenCode, "▰" Cursor, "▸" agente (src/pane.rs:646, src/app.rs:5492)
- [x] Unread bell on the card; tooltip "Sin leer (Ctrl+Shift+U)" (src/app.rs:5499)
- [x] Close "×" on the card; first click turns it into "¿cerrar?", second click closes (src/app.rs:5504, src/app.rs:4017)
- [x] Project chip with the project name and its tooltip (src/app.rs:5527)
- [x] Project icon button beside the card: committed logo, else the owner's GitHub avatar, else an emoji or letters; tooltip "Cambiar el icono de <name>" (src/app.rs:6751, src/icon.rs) The picture he picks with "Elegir imagen…" wins over all of them in hangar-next too since `ui_tests_picks.rs`; before, its prompt had no way to pick one.
- [x] Placeholder "·" with tooltip "Esta carpeta no está en ningún repo conocido" when the folder has no project (src/app.rs:6742)
- [x] Changing a project icon: prompt "Icono de <name> (emoji o letras)" (src/app.rs:6777)
- [x] "Elegir imagen…" in that prompt, tooltip "PNG, JPEG, WebP o SVG de hasta 1 MB": the system's file dialog, the picture kept as the project's logo, a refused one says why in the prompt; an emoji typed later drops the logo (src/app.rs:7161, src/app.rs:7201) hangar-next adds "Quitar el logo". Windows Forms on Windows, zenity or kdialog on Linux (Linux not run here; its arguments are unit tested)
- [x] Branch line "⎇ <branch>", "(sin rama)" for none, and a "principal" marker with tooltip "Es la rama principal del repo" (src/app.rs:5555)
- [x] Pull request badge "#N" with a state dot; tooltip "PR #N <state>"; clicking opens the PR in the browser (src/app.rs:5692)
- [x] Pull request row only exists when there is a pull request (src/app.rs:5595)
- [x] Status line at the bottom right: age ("ahora", "hace 33 min") or the waiting reason (src/app.rs:5579, crates/hangar-core/src/view.rs:460)
- [x] Waiting reasons: "te necesita", "terminó, sin contestar", "sin leer", "trabada", "dormida" (crates/hangar-core/src/view.rs:272)
- [x] A finished session whose last reply ends with the "⏭️ Te necesito para:" footer shows "te necesita: <what>" or "no te necesita" (src/app.rs:5590, README.md:405)
- [x] Clicking the card focuses the session (src/app.rs:5666)
- [x] Card is rewritten in place twice a second; the list rebuilds only when order or structure changes (src/app.rs:3905) hangar-next draws the list from the snapshot every frame and builds it once per message; the order changes only through `reorder`.
- [x] The list holds still: recency rounded to five-minute steps, no reorder while the pointer is in the list or a hover card is open, then a short crossfade (README.md:409) No crossfade: the cards move in one frame.
- [x] Empty states: "Todavía no abriste ninguna sesión.\nApretá + nueva sesión o Ctrl+Shift+T." and "Ninguna sesión pasa los filtros." (src/app.rs:5294, src/app.rs:5282)
- [x] Group headings "<title> (N)" when grouping is on (src/app.rs:5306)
- [x] Free chats grouped under "chats" (crates/hangar-core/src/chats.rs, src/app.rs:4078)

## Session sidebar: right-click menu on a card

- [x] Section "Abrir en": "VS Code", "Gestor de archivos", "Terminal" (crates/hangar-core/src/platform.rs:216, src/app.rs:6252) Tested: `the_cards_menu_lists_the_gtk_sections_and_each_entry_does_its_part` (`ui_tests_parity.rs`).
- [x] Linux opens `code`, `nautilus`, `ptyxis --new-window -d` (Linux only) (crates/hangar-core/src/platform.rs:218) Shared `hangar_core::platform::outside_programs`. Not run on Linux in this round.
- [x] Windows opens `code.cmd`, `explorer.exe`, `wt.exe -d` (Windows only) (crates/hangar-core/src/platform.rs:225) Tested: same test reads the three labels; the programs are `hangar_core::platform::outside_programs`.
- [x] Error "No pude abrir <program>: ..." when the program fails to start (src/app.rs:6266) Tested: `a_failed_program_says_which_one_could_not_start` (`ui_tests_parity.rs`).
- [x] Section "Copiar": "Ruta del worktree", "Nombre de la rama" (src/app.rs:6272) Tested: `the_cards_menu_lists_the_gtk_sections_and_each_entry_does_its_part` (the copy is iced's clipboard task, not run by the simulator).
- [x] Section "Marcar como": each of the four states; pausing sticks, the others are overridden by the next hook (src/app.rs:6287) Tested: `dialogs::marking_offers_the_four_states_but_the_one_it_is_in`.
- [x] "sin leer" / "leída" toggle; the mark is saved in the config and survives restart (src/app.rs:6310, README.md:381) Tested: `the_cards_menu_lists_the_gtk_sections_and_each_entry_does_its_part` (the mark goes to hangard, which saves it).
- [x] Section "Worktree": "Actualizar desde la rama principal" fast-forwards onto the remote default branch (src/app.rs:6328, src/app.rs:6639) Tested: the entry is in `the_cards_menu_lists_the_gtk_sections_and_each_entry_does_its_part`; the fast-forward itself is read in `menu_do`, not tested.
- [x] "Borrar el worktree…" with a confirmation naming project, branch, folder and how many sessions close; button "Borrar el worktree" (src/app.rs:6340, src/app.rs:6397) Tested: `dialogs::deleting_a_worktree_names_what_goes_and_refuses_the_main_checkout`.
- [x] Deleting refuses uncommitted or untracked work through `git worktree remove`, and never deletes the branch (README.md:654) Done by hangard.
- [x] "Quitar <name> de Hangar" removes the project from the list (src/app.rs:6354) Tested: `quitar_takes_the_project_off_the_list_and_touches_nothing_on_disk` (`ui_tests_parity.rs`).

## Session sidebar: options popover, filters, sort, views

- [x] "Opciones" button; tooltip "Agrupar, ordenar, filtrar y vistas" (src/app.rs:1268) Tested: `the_sidebar_header_counts_sessions_and_its_buttons_open_their_dialogs`; tooltip read in `sidebar.rs`.
- [x] "Agrupar por": "Ninguno", "Estado", "PR", "Proyecto" drawn as headings; "Sin PR" group (src/app.rs:1302, crates/hangar-core/src/view.rs:71) Tested: `opciones_draws_every_gtk_section_and_its_chips_change_the_filters` (`ui_tests_parity.rs`), `cards::grouping_by_project_puts_free_chats_under_chats_and_numbers_the_cards`.
- [x] "Ordenar por" dropdown: "atención" (default), "estado", "proyecto", "título", "orden de apertura" (src/app.rs:1304, crates/hangar-core/src/view.rs:25) Tested: `cards::the_five_sorts_order_like_the_window`; the dropdown is drawn in `opciones_draws_every_gtk_section_and_its_chips_change_the_filters`.
- [x] State filter toggles, any number at once, tooltip "Mostrar las sesiones en <estado>" (src/app.rs:2701) Tested: `cards::filters_keep_the_states_unread_and_hide_the_main_checkout`, `a_status_bar_count_turns_its_state_filter_on_and_off`; tooltip read in `sidebar.rs`.
- [x] "🔔 sin leer" filter toggle, an alternative to the states; tooltip "Mostrar además las sesiones con algo sin leer, en el estado que sea" (src/app.rs:2740) Tested: `opciones_draws_every_gtk_section_and_its_chips_change_the_filters`.
- [x] "Todos" clears the state filters (src/app.rs:2758) Tested: same test.
- [x] Attention mode toggle "◉ solo lo que te espera" above the state filters (src/app.rs:2778) Tested: same test.
- [x] "Filtros": "Ocultar la rama principal", "Ocultar detached HEAD" (src/app.rs:1306) Tested: same test.
- [x] "Proyecto": searchable project filter, "Buscar proyecto", "Todos los proyectos" (src/app.rs:1318, src/app.rs:2836, src/app.rs:2868) Tested: `the_project_filter_shows_whole_names_filters_as_typed_and_keeps_the_chosen_one`, `cards::the_chosen_project_stays_first_and_the_search_filters_the_rest`.
- [x] "Vistas": saved views list, each applies every filter at once, with a cross "Borrar esta vista"; empty text "Todavía no guardaste ninguna vista" (src/app.rs:1320, src/app.rs:2911, src/app.rs:2934) Tested: `a_saved_view_applies_every_filter_at_once_and_its_cross_deletes_it` (`ui_tests_parity.rs`), `saved_views_move_up_and_down_in_the_options`.
- [x] "Guardar la vista actual" asks "Nombre de la vista" (src/app.rs:2955, src/app.rs:3040) Tested: `opciones_draws_every_gtk_section_and_its_chips_change_the_filters`.
- [x] "Quitar la vista y limpiar los filtros" (Ctrl+Shift+X) puts the list back as it opens (src/app.rs:2969, src/app.rs:3022) Tested: `clearing_the_view_puts_the_list_back_as_it_opens` (`ui_tests_parity.rs`).
- [x] Beyond GTK (docs/roadmap.md "Smaller features"), hangar-next only: "Pull request" filter in Opciones (abierto, borrador, integrado, cerrado, sin PR) kept with a saved view; `↑` `↓` reorder saved views; "Fijar arriba" / "Desfijar" in a card's menu keeps a session at the top with 📌, saved as `config.pinned`; a status bar count ("1 te necesita") turns that state filter on and off (docs/context-ui.md N11) Tested in `ui_tests_picks.rs`
- [x] Current filters and views persist in the config (crates/hangar-core/src/config.rs:197) Tested: `cards::a_view_record_round_trips_its_filters`, `a_config_another_client_saved_shows_its_views_at_once`.

## Attention row and attention mode

- [x] Row above the filters: "◉ Te necesita: <title> · <project>". Removed from hangar-next on 2026-11-30 at the user's request; Ctrl+Shift+A still goes to that session. Tested: `ui_tests_parity::no_attention_row_is_drawn_and_ctrl_shift_a_still_goes_to_the_asker`.
- [x] Clicking the row goes to that session (src/app.rs:5226) Tested: `the_attention_row_goes_to_the_asker_and_ctrl_shift_a_does_too` (`ui_tests_parity.rs`).
- [x] Ctrl+Shift+A jumps to that session; does nothing when nobody asks (src/app.rs:6958) Tested: same test.
- [x] Attention mode (Ctrl+Shift+Y): three groups te necesita, trabajando, listo; latest first; working, asking, or spoken in the last eight hours; paused never appears; recency from the transcript file (src/app.rs:2986, README.md:398)

## Hover card and live preview

- [x] Hovering a card's status line (class `hangar-peek`, short delay) opens the preview; the rest of the card opens nothing; the card on screen opens nothing (src/app.rs:5609, docs/ui.md:131) Read in `sidebar.rs` (only the status line has the `mouse_area` that sends `PeekEnter`); the delay and opening are tested in `the_hover_card_of_a_sleeping_session_reads_as_text_with_its_reply_box`.
- [x] Running session: its live terminal borrowed into the popover, scrollable, typing goes to that session; hint "En vivo. Lo que escribas acá le llega a esta sesión; Esc o sacar el puntero cierra." (src/app.rs:5887, src/app.rs:5922) Tested: `the_hover_card_takes_the_keyboard_only_once_clicked_and_esc_still_reaches_the_agent`, `terminal_view::a_preview_shrinks_the_grid_to_fit_its_box`.
- [x] Esc in the live preview closes it and is not passed to the agent (src/app.rs:6882) Tested: `the_hover_card_takes_the_keyboard_only_once_clicked_and_esc_still_reaches_the_agent`.
- [x] Shift+Enter, copy, paste and zoom go to the previewed session while it has the keyboard (docs/ui.md:135) Tested: typing goes to the preview in `the_hover_card_takes_the_keyboard_only_once_clicked_and_esc_still_reaches_the_agent`; copy, paste and zoom read in `typing_target`.
- [x] Text card for sleeping or ended sessions: title, "<project> · <state>", "⎇ <branch>  ·  rama principal", "Última actividad: ...", folder (src/app.rs:5725) Tested: `the_hover_card_of_a_sleeping_session_reads_as_text_with_its_reply_box` (`ui_tests_parity.rs`).
- [x] "Te está preguntando": last eight screen lines for a session asking, prompt frame removed (src/app.rs:5795, src/app.rs:92) hangar-next shows an asking session's live terminal in the card, question included; the eight lines show for one whose shell ended. Tested: `a_session_asking_shows_its_question_in_the_hover_card_when_its_shell_ended` (`ui_tests_parity.rs`).
- [x] "Lo último": opening of the last message, drawn as markdown (520 chars, last 12 turns read) (src/app.rs:5801, src/app.rs:96) Tested: `local::the_last_message_is_also_read_as_markdown`.
- [x] "Links" row: up to 12 PR, Jira, Linear and artifact buttons that open in the browser (src/app.rs:5776, src/app.rs:5825) Tested: `the_hover_card_names_an_artifact_by_its_title_never_by_its_id`, `the_keyboard_list_opens_a_hover_card_and_its_number_keys_open_its_links`.
- [x] "Abrir" section: ticket, pull request and repository buttons; ticket URLs from `ticket_links` (src/app.rs:5821, README.md:519) Read in `sidebar.rs`; the links come from the same tested `ticket_links` reading. No simulator test.
- [x] Reply box "Responder sin entrar…", send button "Enviar (Enter)", turns to "Enviado"; card stays open while text is written (src/app.rs:6015) Tested: `the_hover_card_of_a_sleeping_session_reads_as_text_with_its_reply_box` (`ui_tests_parity.rs`), `a_reply_being_written_keeps_the_hover_card`.
- [x] Both cards refresh twice a second while open (src/app.rs:3857) Drawn every frame from the snapshot.
- [x] Card expires about a second after the pointer leaves it and the card; menus close it first (docs/ui.md:143) Tested: `the_hover_card_of_a_sleeping_session_reads_as_text_with_its_reply_box` (the expiry) and `every_popover_closes_on_a_click_outside_it_and_on_escape`.

## Terminal

- [x] Real terminal per session running Claude Code in the worktree (src/pane.rs:129)
- [x] Linux uses VTE; Windows uses Hangar's own GPU terminal (src/terminal.rs:3). hangar-next draws its own GPU terminal on both (`terminal_view.rs`); not run on Linux here
- [x] Sleeping session shows "Sesión dormida. Enter, o un clic en su tarjeta, retoma la conversación."; nothing starts until opened, then `--resume` (src/pane.rs:20, README.md:391)
- [x] Restore: `claude --resume <id>`, else `claude --continue` (README.md:667). hangard builds it (`wake_command`, tested in `crates/hangard/src/daemon.rs`)
- [x] Shift+Enter sends LF so Claude Code breaks the line; `HANGAR_SHIFT_ENTER` picks another encoding (src/app.rs:6905, docs/windows.md:73)
- [x] Ctrl+Shift+C copies the selection (src/app.rs:6946)
- [x] Ctrl+Shift+V pastes; a clipboard image is written to `~/.local/state/hangar/clips/<timestamp>.png` and its path typed (src/app.rs:6951, src/app.rs:6999)
- [x] Ctrl+= or Ctrl++ bigger, Ctrl+- smaller (min 0.5), Ctrl+0 default font size (src/app.rs:6891). hangar-next's minimum is 7 px
- [x] Font from the config `font` field (crates/hangar-core/src/config.rs:181)
- [x] Scrollback of SCROLLBACK_LINES (crates/hangar-core/src/terminal.rs, src/terminal/vte.rs:15)
- [x] Bell is silent; it feeds the state dot and a notification; cursor does not blink in VTE (src/terminal/vte.rs:120). hangar-next also flashes the tab and header of a session not typed in (`docs/terminal-experience.md` item 10)
- [x] Mouse pointer autohides while typing (Linux only) (src/terminal/vte.rs:18). Behind `cfg!(target_os = "linux")` in `terminal_view.rs`, tested on Windows through `pointer_hidden`, not run on Linux
- [x] Own terminal: drag to select, double click selects a word, triple click a line, dragging past an edge scrolls into the scrollback (Windows only) (src/terminal/own.rs:1025)
- [x] Own terminal: mouse reporting to programs that ask for it (Windows only) (src/terminal/own.rs:1076)
- [x] Own terminal: wheel and touchpad scroll, smooth, with wheel steps sent to full-screen programs (Windows only) (src/terminal/own.rs:932)
- [x] Own terminal: Shift+PageUp / Shift+PageDown scroll a page (Windows only) (src/terminal/own.rs:888)
- [x] Own terminal: input method and dead keys, AltGr typing `@ \ ~ { } [ ] #` (Windows only) (src/terminal/own.rs:784, crates/hangar-core/src/platform.rs:237)
- [x] Own terminal: bracketed paste of multi-line text (Windows only) (src/terminal/own.rs:769)
- [x] Not in the own terminal yet: search, clickable links, blinking cursor, kitty keyboard protocol (docs/windows.md:57). hangar-next has search and links; like the own terminal, no blinking cursor and no kitty protocol (`docs/terminal-experience.md`, Not planned)
- [x] Windows shell is Git Bash, else PowerShell; never WSL bash (Windows only) (docs/windows.md:47)
- [ ] Closing a session on Windows ends its process tree with `taskkill /T` (Windows only) (docs/windows.md:55). hangard does it (`platform::process::hang_up`), read in the code; no test, since one would end processes

The items above were checked in T33b by `crates/hangar-next/src/terminal/widget_tests.rs`, which
drives the real widget tree across frames, and by the tests each note names.

Terminal links, find and the mouse in hangar-next (T33, `docs/terminal-experience.md`), checked
through iced's simulator in `crates/hangar-next/src/app/ui_tests_terminal.rs` and its pictures,
not yet in a window he drove:

- [x] Ctrl over a link underlines all of it, wrapped rows and OSC 8 cells of one id included; after 500 ms "Ctrl+clic abre …"; Ctrl+click opens it, a plain click selects
- [x] A path such as `src/app.rs:42:7` is a link only once it exists; it opens at its line through `terminal::open_path_at`
- [x] An OSC 8 link of another scheme (`javascript:`) is refused with a notice
- [x] Right-click on a link adds "Abrir enlace" and "Copiar enlace"
- [x] Ctrl+Shift+F, or the leader then `/`, opens "Buscar en la terminal": counter "11 de 11", Enter goes up, Esc goes back to the live screen; a click on the terminal gives the keyboard back
- [x] A scrollbar that moves the view and marks each match; a touchpad draws the part of a row it moved
- [x] Claude Code's full mouse mode hears press, drag with the button held and release, so selecting in its prompt works; plain motion is reported too
- [x] Alt+digit reaches the program in a terminal; selecting copies for the middle button
- [x] The Win+. emoji panel and composed input (needs iced's `advanced` feature, bug 23)

## Session header

- [x] Header dot, session name as a button (click renames; tooltip "Renombrar (Ctrl+Shift+R)"), branch and path labels (src/app.rs:975) Tested: `the_session_header_buttons_open_their_views_and_name_their_keys` (`ui_tests_parity.rs`).
- [x] Rename prompt "Renombrar pane" (src/app.rs:7045) Tested: same test.
- [x] File tree toggle; tooltip "Ver el árbol de archivos (Ctrl+Shift+B)" (src/app.rs:995) Tested: the "▤" button is in the same test; tooltips of the header are read in `shell.rs`.
- [x] "Abrir esta sesión en VS Code (Ctrl+Shift+E)"; one VS Code window per worktree (`code <folder>`) (src/app.rs:6672) Read in `shell.rs`: "⧉" sends `External(code, folder)`, whose failure is tested in `a_failed_program_says_which_one_could_not_start`.
- [x] "Abrir la carpeta de esta sesión" (src/app.rs:6677) Read in `shell.rs`, the same `External` path.
- [x] Conversation button: "Conversación: leer esta sesión como charla, y volver a su terminal (Ctrl+Shift+H)" (src/app.rs:6710) The activity bar's ">_" and "¶" switch too, with Ctrl+1 and Ctrl+2, and Alt+Left goes back to the previous mode. Tested: `ctrl_shift_h_shows_the_conversation_and_back_with_the_terminal_kept`, `the_activity_bar_switches_between_terminal_and_conversation`.
- [x] "Cambios: lo que todavía no está commiteado (Ctrl+Shift+D)" (src/app.rs:6715) Tested: `the_session_header_buttons_open_their_views_and_name_their_keys` ("±" opens the code view), `hangar_diff_and_shot_views_open_the_view_they_name`.
- [x] "Commits: el historial de esta rama (Ctrl+Shift+L)" (src/app.rs:6720) Tested: `the_commits_panel_filters_by_message_or_author_and_counts_the_commits`; the button is read in `shell.rs`.
- [x] "Rama: todo lo que cambia, como en un pull request (Ctrl+Shift+K)" (src/app.rs:6725) Tested: `marking_a_file_viewed_tells_the_daemon_for_that_session_and_base` (the branch review); the button is read in `shell.rs`.
- [x] "Buscar en todos los archivos (Ctrl+Shift+F)" (src/app.rs:6730) Tested: `the_search_finds_text_in_the_worktree`. hangar-next's tooltip says "(Ctrl+. b)": Ctrl+Shift+F is the terminal's find bar there (T33).

## Tabs and panes

- [x] Tab strip over the main area: terminals, files, patches, commits, search, conversation (src/tabs.rs). In hangar-next the pane's strip holds the worktree's terminals; files and reviews are tabs of the session's code view, commits and search its side panels, the conversation a toggle in the header Tested: `a_tab_closes_after_asking_once_like_a_card`, `the_plus_menu_opens_an_agent_tab_in_the_same_pane`.
- [x] Tabs belong to their session and go when it closes (src/app.rs:1650) Tested: `a_file_opened_twice_keeps_one_tab_and_the_tabs_go_with_their_session`.
- [x] "+" on the strip opens another Claude Code terminal in the same worktree; tooltip "Otra terminal en este worktree" (src/tabs.rs:218) Tested: `the_plus_menu_opens_an_agent_tab_in_the_same_pane`; tooltip read in `shell.rs`.
- [x] Empty main area: "Elegí un worktree y apretá + para abrir Claude Code" (src/tabs.rs:228) Tested: `the_tab_strip_offers_another_terminal_and_names_each_tab` (`ui_tests_parity.rs`).
- [x] Opening the same file twice focuses its tab; two same-named tabs grow their folder (src/tabs.rs:123) Tested: `a_file_opened_twice_keeps_one_tab_and_the_tabs_go_with_their_session`, `tabs::two_files_of_one_name_grow_their_folders_and_others_keep_the_name`.
- [x] Unsaved edits mark the tab with a dot (src/tabs.rs:582) Tested: `ide::tests::a_file_tab_with_unsaved_edits_wears_a_dot_instead_of_its_cross`.
- [x] Single-instance tabs "Commits", "Rama", "Buscar" are icon only; every tab has a tooltip; a file tab's tooltip is its full path (src/tabs.rs:75). In hangar-next they are the header's icon buttons ◷ ⎇ ⌕ with tooltips; terminal tabs show name and folder, file tabs their full path Tested: the header buttons in `the_session_header_buttons_open_their_views_and_name_their_keys`; tooltips read in `shell.rs`.
- [x] Tab close "×" with tooltip "Cerrar" (src/tabs.rs:379) Tested: `a_tab_closes_after_asking_once_like_a_card`; tooltip read in `shell.rs`.
- [x] Closing a file tab with unsaved edits saves them first (src/app.rs:1621) Tested: `ide::tests::closing_a_tab_with_unsaved_changes_saves_them_first`.
- [x] Ctrl+PageDown / Ctrl+PageUp walk the strip (src/app.rs:6874) Tested: `ctrl_page_down_walks_the_tabs_and_ctrl_w_never_closes_a_terminal` (`ui_tests_parity.rs`).
- [x] Ctrl+W closes the tab on screen unless it is a terminal (src/app.rs:6866) Tested: same test and `the_viewer_is_a_tab_of_its_pane_that_closes_with_its_cross_or_ctrl_w`.
- [x] Right-click a tab: "Cerrar", "Cerrar las demás (N)", "Cerrar las de la derecha (N)", "Cerrar todas (N)" (src/app.rs:1426) Tested: `dialogs::the_tab_menu_offers_only_what_exists_and_counts_it`. They follow the card's own entries. Tested: `a_right_click_on_a_tab_opens_its_cards_menu_with_the_closing_entries_after_it` (`ui_tests_parity.rs`).
- [x] Bulk close that takes a terminal asks "¿Cerrar también el agente?" / "¿Cerrar también los N agentes?", offers "Cancelar", "Solo las vistas", "Cerrar todo, el agente incluido" (src/app.rs:1500) Tested: `dialogs::closing_agents_asks_with_their_names_and_counts`, `a_confirmation_has_cancelar_and_its_named_action`.
- [x] Each session remembers whether it was left on the conversation or the terminal, across restarts (README.md:574, crates/hangar-core/src/config.rs:26) Tested: `a_session_left_on_its_conversation_opens_on_it_after_a_restart`.

## File explorer

- [x] Tree pane toggled with Ctrl+Shift+B or "Árbol de archivos"; header "Sin sesión" when none (src/explorer.rs:72) Tested: `ide::tests::the_bar_opens_the_panels_the_review_and_the_terminal`. hangar-next has a tree per session, so no "Sin sesión" header.
- [x] Header buttons: "Archivo nuevo", "Carpeta nueva", "Plegar todo", "Volver a leer la carpeta y git" (src/explorer.rs:116) Tested: `ide::tests::the_explorer_header_and_the_menu_reach_their_messages`.
- [x] Icons per row tinted by language; git marks `M`, `A`, `D`, `?` rolled up into folders (README.md:580) Read in `ide/view.rs`; the marks come from hangard's rows. No test.
- [x] Expanded folders persist in the config (crates/hangar-core/src/config.rs:185) Tested: `ide::files::open_folders_are_kept_per_worktree`, `ide::tests::open_folders_come_back_in_a_new_view_of_the_same_worktree`.
- [x] Inline box for new file, new folder and rename; Esc or clicking away cancels; rename preselects the stem (src/explorer.rs:486, src/explorer.rs:504) Tested: `ide::tests::a_new_file_from_the_menu_is_named_inline_made_and_opened`, `ide::tests::rename_preselects_the_name_and_delete_asks_first`.
- [x] Right-click: "Archivo nuevo", "Carpeta nueva", "Ver cambios" (only for changed files), "Copiar ruta", "Copiar ruta relativa", "Copiar nombre", "Duplicar", "Abrir terminal acá", "Buscar en esta carpeta", "Abrir la carpeta contenedora", "Abrir con otra aplicación", "Renombrar", "Borrar" (src/explorer.rs:627) Tested: `ide::tests::right_click_lists_the_gtk_entries_and_ver_cambios_only_for_a_changed_file`.
- [x] Right-click on empty space below the rows acts on the folder (src/explorer.rs:160) Tested: same test (the empty space is the worktree).
- [x] Delete confirmation "¿Borrar «<name>»?" with "Cancelar" / "Borrar" (src/explorer.rs:747) Tested: `ide::tests::the_explorer_header_and_the_menu_reach_their_messages`.
- [x] Error dialog with "Entendido", closes on Esc or Enter (src/explorer.rs:821) Tested: same test (the click); Esc and Enter read in `Ide::key`.
- [x] Opening a file expands the tree down to it (README.md:603) Tested: `ide::tests::opening_a_file_opens_the_tree_down_to_it`.

## Editor

- [x] GtkSourceView editor per file tab, own cursor, undo and unsaved edits (src/editor.rs:26) Tested: `hangar-editor` `buffer` and `editor` tests, `ide::tests::clicking_a_file_opens_it_in_a_tab_once`.
- [x] Syntax colours from Hangar's scheme; `.env` read as shell (crates/hangar-core/src/theme.rs, README.md:591) Tested: `highlight::every_language_has_a_grammar_whose_query_compiles`, `language::languages_come_from_the_file_name`.
- [x] Line numbers, current line, bracket matching, auto indent, indent on tab, margin at 100 columns (src/editor.rs:63) Tested: `ops::brackets_match_across_nesting_in_both_directions`, `ops::enter_indents_after_a_brace_and_splits_a_pair`, `ops::indent_and_outdent_touch_whole_lines`; line numbers and the current line are seen in the `code-*.png` pictures of `snapshots_of_every_view_at_two_sizes`; the 100-column margin is read in `hangar-editor/src/view.rs`.
- [x] Undo Ctrl+Z; loading a file is not undoable (src/editor.rs:274) Tested: `editor::typing_moving_and_undo_through_messages`, `buffer::dirty_follows_the_saved_step_through_undo_and_redo`.
- [x] Status bar "línea N, columna M ... · <language>", with selection size (src/editor.rs:484) Tested: `ide::tests::a_hash_in_quick_open_asks_for_workspace_symbols_and_enter_opens_one` ("línea 2, columna 11").
- [x] Ctrl+S or Ctrl+Shift+S saves (src/app.rs:6854, src/app.rs:6925) Tested: `keymap::vs_code_defaults_map_to_commands`, `editor::saving_detects_a_file_changed_on_disk`.
- [x] Ctrl+F find, Ctrl+H or Ctrl+Shift+F in an editor find and replace: "Buscar", "Reemplazar por", "Reemplazar", "Todo"; matches counted; Enter and arrows walk them; Esc closes (src/editor.rs:109, src/app.rs:6845) Tested: `editor::find_selects_matches_and_replace_all_is_one_undo` and the `find` tests.
- [x] Editor keys only belong to the editor while it is the tab on screen (src/app.rs:6844) Tested: `ide::tests::the_views_keys_never_take_one_the_editor_uses`, `ide::tests::a_key_the_editor_has_no_use_for_goes_back_to_the_window`.
- [x] File changed on disk: a clean buffer reloads keeping the cursor; a dirty one warns "El archivo cambió en disco y tenés cambios sin guardar. Guardar los pisa." (src/editor.rs:531) Tested: `editor::saving_detects_a_file_changed_on_disk`, `ide::tests::a_change_on_disk_reads_the_tree_again_and_keeps_watching`.
- [x] F1 or Ctrl+Shift+O: fuzzy file picker "Abrir archivo", placeholder "Parte del nombre o de la ruta" (src/app.rs:2047) In hangar-next from a terminal or the conversation (src/app.rs:7259, src/app.rs:7372); inside its code view they stay the command palette and the file's symbols, and Ctrl+K's hint says so. Tested: `f1_and_ctrl_shift_o_open_the_file_picker_at_a_terminal`.
- [x] F12 or Ctrl+click jumps to the definition; several definitions open search with the name typed (src/app.rs:6822, src/app.rs:2557) Tested: `ide::tests::a_definition_in_another_file_opens_it_and_alt_left_comes_back`.
- [x] Hover over a name shows its signature and doc comment, hint "Ctrl+click para ir · F12 desde el cursor" (src/app.rs:2580) Tested: `editor::resting_the_pointer_on_a_name_asks_for_its_hover_quietly`.
- [x] Symbol index for Rust, TypeScript, JavaScript, Python, Go and Ruby (crates/hangar-core/src/symbols.rs) Tested: `hangar-core` `symbols` tests and `a_hash_in_quick_open_asks_for_workspace_symbols_and_enter_opens_one`.

In hangar-next the code view keeps VS Code's keys where they differ from the GTK window: the
file picker is Ctrl+P (F1 is the command palette, Ctrl+Shift+O the file's symbols), Ctrl+Shift+F
searches the folder and Ctrl+H finds and replaces in the file, and several definitions open a
list under the line instead of the search tab. The open folders are kept in
`<state>/hangar-next/explorer.json` rather than `config.json`.

## Diffs, commits and branch

- [x] "Cambios" (Ctrl+Shift+D): uncommitted files on the left, patch on the right; untracked shows as added (src/app.rs:1778) Tested: `hangar_diff_and_shot_views_open_the_view_they_name`, `ide::tests::ctrl_shift_g_asks_for_this_sessions_review_and_shows_the_viewed_marks`.
- [x] "Commits" (Ctrl+Shift+L): branch history newest first, filter "Filtrar por mensaje o autor", refresh "Volver a leer el historial", "los últimos N commits" (src/commits.rs:65) Tested: `ide::tests::the_commits_panel_filters_by_message_or_author_and_counts_the_commits`.
- [x] Opening a commit shows its files beside its patch (src/app.rs:1820) Tested: `ide::tests::a_commit_opens_its_own_review_tab_beside_the_sessions`.
- [x] "Rama" (Ctrl+Shift+K): everything the branch changed against `origin/HEAD`, `main` or `master`; error when none is found (src/app.rs:1741, src/app.rs:1760) Tested: `context::a_branch_is_read_against_the_default_one`, `ide::tests::marking_a_file_viewed_tells_the_daemon_for_that_session_and_base`.
- [x] "Solo el diff" / "Archivo completo" toggle with their tooltips (src/diffview.rs:109) Tested: `ide::tests::the_review_offers_only_the_diff_or_the_whole_file`, `diff::the_whole_file_opens_every_gap_and_only_the_diff_folds_them_again`.
- [x] Refresh "Volver a leer"; empty "Nada cambió todavía" (src/diffview.rs:131, src/diffview.rs:250) Tested: `ide::tests::an_empty_review_says_nothing_changed_and_volver_a_leer_reads_it_again`.
- [x] Added lines green, removed red, hunk and file headers banded (README.md:620) Tested: `diff::both_sides_get_colours_by_line_number`.
- [x] Double-click a file in any list opens it in an editor tab (src/diffview.rs:314) Read in `ide/view.rs` (a click on a review file opens it). No test of the double click.
- [x] "Ver cambios" from the tree opens one file's patch (src/app.rs:1721) Tested: `ide::tests::right_click_lists_the_gtk_entries_and_ver_cambios_only_for_a_changed_file`.

## Search

- [x] "Buscar" tab (Ctrl+Shift+F): "Buscar en todos los archivos", results grouped by file with counts, match in bold; click opens the line (src/searchview.rs:79) Tested: `ide::tests::the_search_finds_text_in_the_worktree`, `ide::tests::typing_in_the_search_box_runs_the_search`.
- [x] Toggles "Aa" ("Distinguir mayúsculas"), whole word, ".*" ("Expresión regular") (src/searchview.rs:56) Tested: `ide::tests::the_search_panel_shows_more_results_on_request_and_offers_its_toggles`, `ide::tests::replacing_on_disk_respects_case_word_and_keeps_line_endings`.
- [x] "Incluir, por ejemplo *.rs" glob; folder scope with "Buscar en todo el worktree" to clear it (src/searchview.rs:81, src/searchview.rs:99) Tested: same test (the box) and `ide::tests::duplicate_opens_the_copy_and_search_here_limits_the_search` (the scope and "Buscar en todo el worktree").
- [x] "Mostrar N resultados más", "más de" when truncated, "La búsqueda no terminó." (src/searchview.rs:262, src/searchview.rs:291, src/searchview.rs:242) Tested: `ide::tests::the_search_panel_shows_more_results_on_request_and_offers_its_toggles`, `ide::tests::search_results_say_how_many_and_cut_the_line_around_the_match`.
- [x] ripgrep when present, `git grep` otherwise (README.md:618) Done by `hangar_core::search`, tested there.

## Conversation view

- [x] Ctrl+Shift+H toggles the session as a conversation tab "Conversación", terminal stays live (src/app.rs:1844, src/tabs.rs:109)
- [x] Turns drawn as widgets: headings, bullets, tables, quotes, fenced code in editor colours; clickable links; speakers "vos" / "el agente" (src/md.rs, src/app.rs:6121)
- [x] Copy button per message "Copiar este mensaje" turning to "Copiado" (src/chatview.rs:735)
- [x] Tools and thoughts collapsed in one row; "pensó · ..."; a tool opens its JSON arguments and answer; failed tool in red; "sin respuesta todavía" (src/chatview.rs:831)
- [x] Box: Enter sends, Shift+Enter breaks the line; a sleeping session is woken first (src/chatview.rs:223)
- [x] Send button "Enviar (Enter)" (src/chatview.rs:242)
- [x] "/" button "Comandos y skills": searchable list "Buscar un comando" from Claude Code, both profiles and the project (src/chatview.rs:251, src/chatview.rs:349)
- [x] Clip "Mandarle un archivo o una imagen": copies the file into the state folder and tells the agent the path (src/chatview.rs:265, src/chatview.rs:541)
- [x] Ctrl+V with an image on the clipboard sends it; anything else pastes text (src/chatview.rs:228)
- [x] Key row: Esc "Interrumpir al agente", Enter "Enter solo, para una pregunta que lo espera", ⇧Tab "Cambiar de modo", arrows "Mover la selección", Ctrl+C "Cortar lo que está corriendo" (src/chatview.rs:299)
- [ ] Microphone "Dictar (clic para empezar, clic para parar)" only when the engine is installed; words land in the box; stops alone after three minutes (src/chatview.rs:276, docs/voice.md:44)
- [ ] Dictation records with `pw-record` (Linux only) or Windows MCI (Windows only) (docs/voice.md:55, docs/windows.md:57)
- [x] Notes "no le entendí nada a eso", "esta sesión todavía no reportó su id de Claude Code", "No pude leer la transcripción: …"; where the GTK view said "no encontré la transcripción de esta sesión", hangar-next waits for the file and says "Esperando a Claude Code…", then "Claude Code espera en la terminal" (src/chatview.rs:491, src/chatview.rs:637)
- [x] A file path in a message (`src/view.rs:214`, or a bare name found in the worktree) opens that file on that line (src/app.rs:1865, src/app.rs:1872)
- [ ] Cursor lands in the box when the conversation is shown (README.md:574)
- [x] Reads the transcript only when it moved (README.md:577)

hangar-next chat mode (T13) also has, beyond the GTK view: turns followed in real time by
`hangar_chat::Follower` on a worker thread, only the turns near the viewport drawn, older turns
paged in at the top, search (Ctrl+F) and jumps between his messages (Alt+Up / Alt+Down), the
footer pinned above the box, a strip of subagents and background commands that each open their
own live view, a header with model, context, cost and limits from the status line tee (context
from the transcript when the tee's file is missing), pictures inline that open large, and
(T13b) runs of the agent's tool-only turns folded into one row ("14 herramientas · Bash ×7 ·
AskUserQuestion ×6 · TaskStop ×1 · 1 falló") and turn times in the local zone ("27 nov 20:52").

T13b seen working on a trial profile with a copy of a real transcript: the "/" list, opened by
the `/` button or by typing `/`, lists Claude Code's commands, the session profile's commands and
skills, its enabled plugins and the project's `.claude/skills` (in hangar-next the profile is the
one the transcript lives in, so a session of one profile does not offer the other's). The clip,
Ctrl+V of a picture and paths opened at their line are covered by unit tests (copy into the
state folder, the sentence to the agent, bitmap to PNG, `path:line:column`) but were not pressed
in a window, since both open system dialogs or programs. The microphone is drawn dimmed while
the engine is missing, its tooltip naming the files to install; dictation itself was not tried.
Still unchecked for the same reason as before: each line above was seen only in part (the note
"esta sesión todavía no reportó su id de Claude Code" is drawn; "Copiar", "Enviar" and the key
row are drawn but were not pressed).

Chat mode formatted like T3 Code (T35, `docs/chat-experience.md`, "What T35 built"), checked
here through iced's simulator in `crates/hangar-next/src/app/ui_tests_chat.rs` and its
pictures, not yet in a window he drove:

- [x] A task notification is one row, "cargo test terminó" with ✓ or a red ✗, never raw tags under "vos"; open, it shows the result, "Abrir la salida" and "Ir a la llamada" (both clients; GTK through `src/chatview.rs`)
- [x] His slash command and shell command are his lines (`/loop 5m /foo`, `! cargo test`); an interruption and a compaction are dividers ("Interrumpiste al agente", "Conversación compactada · 314k → 31k tokens")
- [x] The strip shows only running tasks and failed ones not yet opened; the rest behind "N terminadas · M falló", which lists them with "Abrir la salida"
- [x] An edit shows its file and `+N −M` folded under its turn or its closed run of tools, and opens into its diff with both line numbers and "Abrir en el editor"
- [x] A message of 24 lines or more shows its first 12 and "Mostrar todo (N líneas)", and stays open across polls; every turn folds to its head; "Plegar todo" and "Desplegar todo"
- [x] Text selected by dragging across lines and turns, Ctrl+C copies it in order; a click on a link with no drag still opens it
- [x] Resting on a path opens a popover with the lines around its target; moving away first opens nothing
- [x] A code block of more than 20 lines shows its first 12 and "Mostrar todo el código (N líneas)"; Ctrl+E folds the turn under the pointer; `"chat": {"density": "compacta"}` takes padding off
- [x] Paths are read by the terminal's parser (`hangar_core::links`): `path:12:3`, `path(12,3)`, `path:10-20` at its first line, Git Bash's `/c/...`
- [x] Resting on a name in code (`follow_poll`, `Thread::apply`) shows its signature and the lines where it is defined, found in the files the turn touched; a click opens it
- [x] The footer and the background chips share one thin row; two running tasks fold into one "2 en segundo plano" chip behind the play icon; the composer is one row with the key row behind the keyboard icon; at 1280x800 the messages take 79% of the chat area
Checked on 2026-11-28 by the simulator tests in `ui_tests_chat.rs`. The key row now waits
behind the keyboard icon beside the box. Still unchecked above: Enter in the box (the "Enviar" button is
tested, the key is not), the clip and Ctrl+V of a picture (system dialogs), the microphone and
its recorders (no engine installed here), the notes, and the cursor landing in the box (iced's
focus is not observable in the simulator).

- [x] A turn ends with "trabajó 4 min"; his queued messages wait as "En cola" chips; a minimap beside the list marks his messages and failures and jumps to them

## Gallery and screenshots

- [x] Images a message names drawn as thumbnails, up to eight per turn (README.md:557)
- [x] Viewer: Left previous, Right or Space next, Esc closes (src/gallery.rs:140)
- [x] The media panel (the picture icon in the chat header): screenshot groups (one turn, or turns under 60 s apart) with up to eight thumbnails and "Ir al mensaje", then videos, documents and paths; a picture opens in the viewer, a document in the code view, a video in the system's player (no embedded player: it needs GStreamer on Windows)
- [ ] `hangar shot [file.png]` photographs the running window on the next tick; fails while minimised; given up after 20 ticks (src/app.rs:3095, src/app.rs:85)
- [ ] `hangar --screenshot <png> [seconds] [main|files|panel|editor|open|palette|worktree|chat|hover|peek|commands|session|rename|diff|commits|branch|search|newfile|doc|closeall]` (src/main.rs:125, src/app.rs:3119)

## Ctrl+K palette

- [x] Ctrl+K opens one box: sessions "▣ sesión", saved views "☰ vista", worktrees "⎇ worktree", actions "⌁ acción" (src/app.rs:2297, crates/hangar-core/src/palette.rs:24) Tested: `quick::an_empty_box_puts_recent_sessions_first_then_views_worktrees_and_actions`, `ctrl_k_lists_every_kind_and_its_placeholder_says_what_it_takes` (`ui_tests_parity.rs`).
- [x] Placeholder "Sesión, vista, worktree, acción, o un PR, ticket o artifact de una sesión" (src/app.rs:2309) Read in `overlays.rs`: iced's simulator does not expose a placeholder.
- [x] Fuzzy subsequence matching; Up/Down move; Enter runs; Esc closes (src/app.rs:2406) Tested: `quick::keys_turn_back_into_what_to_do`, `quick::typing_ranks_by_the_title_and_a_pasted_link_finds_its_session`.
- [x] A pasted PR, ticket or artifact (`#4021`, `pull/4021`, `FS-519`) puts the sessions holding it first, naming the link; sleeping sessions included (README.md:429) Tested: `quick::typing_ranks_by_the_title_and_a_pasted_link_finds_its_session`.
- [x] Closed free chats listed as "chats · retomar la conversación" (src/app.rs:2283) Choosing one opens a session in its folder, and hangard starts it with `--continue`. Tested: `dialogs::closed_chats_leave_out_the_open_ones`.
- [x] Actions: "Nueva sesión", "Nuevo worktree", "Nuevo chat libre", "Abrir un archivo", "Buscar en los archivos", "Cambios sin guardar", "Commits de la rama", "La rama como pull request", "Árbol de archivos", "Modo panel", "Barra lateral", "Quitar la vista y limpiar los filtros", "Notificaciones", "Ir a la sesión que te necesita", "Modo atención", "Conversación de la sesión", "Seguir trabajando con la tapa cerrada" (src/app.rs:56) Tested: `quick::an_empty_box_puts_recent_sessions_first_then_views_worktrees_and_actions`.
- [x] "Nuevo chat libre (nombre)" creates `~/hangar-chats/<name>` (or `~/hangar-chats-<profile>`) and opens Claude there (src/app.rs:3434, README.md:435) The folder is made by hangard; the prompt is read in `app.rs` (`Ask::NewChat`).

## New session and worktree dialogs

- [x] "Nueva sesión" picker of every worktree of every repo, "Filtrar por proyecto, carpeta o rama", rows "<dir>  —  <branch> · principal", "Ningún worktree coincide", "Esc cierra" (src/app.rs:5321) Tested: `dialogs::the_picker_lists_every_worktree_and_filters_by_project_folder_or_branch`, `modals_close_on_escape_and_a_warning_also_on_enter` (`ui_tests_parity.rs`).
- [x] "+ repo" in the picker adds a repository: folder chooser "Elegí la carpeta del repositorio" (src/app.rs:5340, src/app.rs:7108) In hangar-next since `ui_tests_picks.rs`: the system's folder dialog opens where the repos live, the typed path stays as a fallback with "Elegir carpeta…"; before, only typing. Tested: `plus_repo_opens_the_folder_dialog_where_the_repos_live_and_keeps_the_box`.
- [x] "+ worktree" per repo in the picker: "Nuevo worktree en <repo> (nombre de la rama)" (src/app.rs:5412, src/app.rs:7372) Read in `overlays.rs` and `dialogs.rs` (`Ask::NewBranch`); no simulator test.
- [x] Quick worktree "Nuevo worktree" (Ctrl+Shift+N): "Buscar proyecto", "Rama o ticket, por ejemplo ED-1965 (opcional)", "Crear worktree", "Proyecto", "+ agregar proyecto", "Enter crea · Esc cancela"; empty name becomes a dated one (src/app.rs:7186) Tested: `dialogs::the_quick_worktree_needs_a_project_and_takes_an_optional_branch`, `the_quick_worktree_starts_on_the_projects_of_the_session_and_enter_creates_it` (`ui_tests_parity.rs`).
- [x] Clicking a project creates and opens at once; Enter uses the current session's project (README.md:440) Tested: `clicking_a_project_in_the_quick_worktree_creates_it_at_once` and `the_quick_worktree_starts_on_the_projects_of_the_session_and_enter_creates_it` (`ui_tests_parity.rs`).
- [x] Worktrees land in `workspaces_dir/<repo>/<name>` from the remote default branch (README.md:462) Done by hangard.

## Notifications and toasts

- [x] Bell popover (Ctrl+Shift+I): newest first, "Nada por ahora", each entry with dot and age; clicking goes there and marks read; "Marcar leídas", "Vaciar" (src/app.rs:5142, src/app.rs:5169) Tested: `the_bell_shows_only_with_news_and_its_list_reads_clears_and_goes_there`, `a_bell_entry_goes_to_its_session_and_marks_it_read` (`ui_tests_parity.rs`).
- [x] Only two events notify: a session starts asking, and one finishes while another is on screen (crates/hangar-core/src/notify.rs:105) Tested: `notices::only_asking_and_finishing_elsewhere_notify_and_the_first_list_is_quiet`.
- [x] Desktop notification through GIO with an "app.select-session" action that raises the window on that session (Linux only) (src/app.rs:5064) hangar-next runs `notify-send --action --wait`; a click raises the window on that session, and an older libnotify gets a plain notification. Not run on Linux in this round.
- [x] Windows toasts with a click that opens the session (Windows only) (src/platform/toast.rs:1) Tested: `toast::a_session_name_cannot_break_the_toast`; the click is `Message::ToastClicked`, read in `app.rs`.
- [x] Ctrl+Shift+U toggles unread for the session on screen (src/app.rs:6969) Tested: `ctrl_shift_arrows_walk_the_sessions_and_ctrl_shift_p_pauses` (`ui_tests_parity.rs`).
- [x] Unread from notifications lives as long as the app; the user's own mark is saved (README.md:383) Tested: `cards::an_unread_notification_marks_the_card_and_passes_the_unread_filter`.

## Panel mode, sidebar and window

- [x] Panel mode (Ctrl+Shift+M): hides the terminal, shrinks to the 370 px session list, restores the maximized state on the way back (src/app.rs:3229, src/app.rs:42) Tested: `a_dragged_list_fits_small_windows_and_panel_mode_keeps_its_width`.
- [x] Ctrl+B shows or hides the sidebar (src/app.rs:6833) Tested: `keymap::the_window_shortcuts_of_the_gtk_window_reach_their_actions` and the "☰" click in `the_sidebar_header_counts_sessions_and_its_buttons_open_their_dialogs`.
- [x] F11 full screen (src/app.rs:6807) Read from the window's mode, so leaving full screen another way never breaks the next F11. Tested: `f11_switches_between_full_screen_and_a_window_from_the_current_mode`.
- [x] Ctrl+Shift+Up / Down previous or next session (src/app.rs:6987, src/app.rs:7022) Tested: `ctrl_shift_arrows_walk_the_sessions_and_ctrl_shift_p_pauses` (`ui_tests_parity.rs`).
- [x] Ctrl+Shift+T new session picker, Ctrl+Shift+R rename, Ctrl+Shift+P pause or resume, Ctrl+Shift+W close the session (src/app.rs:6918) Tested: same test and `keymap::the_window_shortcuts_of_the_gtk_window_reach_their_actions`.
- [x] Esc closes the hover card and doc card and still reaches the agent, except inside the live preview (src/app.rs:6882) Tested: `the_hover_card_takes_the_keyboard_only_once_clicked_and_esc_still_reaches_the_agent`.
- [x] Every modal closes on Escape; one that only says something also on Enter; "Enter confirma · Esc cancela" (docs/ui.md:203, src/app.rs:7434) Tested: `modals_close_on_escape_and_a_warning_also_on_enter` (`ui_tests_parity.rs`).
- [x] Generic confirm dialog with "Cancelar" and the named action, optional warning (src/app.rs:6565) Tested: `a_confirmation_has_cancelar_and_its_named_action` (`ui_tests_parity.rs`).
- [x] Warning dialog with "Entendido" (src/app.rs:7149) Tested: `modals_close_on_escape_and_a_warning_also_on_enter`.
- [ ] Single instance: application id `dev.keven.Hangar`, a second launch raises the first window (src/main.rs:415) Not in hangar-next yet: a second window attaches to the same hangard, so nothing is lost, but it does not raise the first.
- [ ] Windows window: Direct Composition, the frame Windows draws, popovers without shadow, per-monitor scaling, follows maximize (Windows only) (src/platform/frame.rs:1, src/app.rs:1109) GTK-specific; hangar-next draws with wgpu in the frame Windows draws and keeps the maximized state (`window.json`). Direct Composition does not apply.
- [x] Windows: `hangarw.exe` opens with no console; log at `~/.local/state/hangar/hangar.log` (Windows only) (src/bin/hangarw.rs, docs/windows.md:39) hangar-next's release build is a window program; without a console it logs to `<state>/hangar-next/hangar-next.log`, and panics to `crash.log`. Tested: `main::the_log_file_takes_over_only_with_no_terminal_at_all`, `main::a_crash_is_logged_with_its_time_place_message_and_backtrace`.
- [x] Ctrl with AltGr on Windows is treated as text, not a shortcut (Windows only) (src/app.rs:6831) Tested: `input::altgr_typing_is_text_and_not_a_chord`.
- [x] Dark theme from the `CSS` constant colour block (src/app.rs:99) hangar-next takes it from `brand/tokens.toml`. Tested: `tokens::the_dark_surfaces_are_neutral_black_not_tinted`.
- [x] Interface text in Spanish; sidebar opens at 370 px (docs/ui.md:215) Tested: `the_sidebar_opens_at_370_pixels` (`ui_tests_parity.rs`).

## Phone client

hangard serves the same page (`crates/hangard/src/phone.rs` wraps `hangar_core::phone`) and
carries out every action the phone queues, notices included; the routes are unit tested in
`crates/hangar-core/src/phone.rs`, and the e2e test
`the_phone_lists_sessions_with_the_token_and_what_it_says_reaches_the_terminal` runs them
against the daemon.

- [x] Served on `127.0.0.1:4477` with a token, reachable over Tailscale; installs to the home screen (docs/phone.md:12, crates/hangar-core/src/phone.rs)
- [x] Session list with filters and search (docs/phone.md:118)
- [x] The window's own list on the phone: its filters, order, headings and pins, and each saved view's (crates/hangar-core/src/view.rs `arranged`)
- [x] A numbered question answered from its card or the end of its conversation (crates/hangar-core/src/choices.rs)
- [x] Pull request checks, diffs with comments on their lines, screenshots, videos and documents (docs/phone.md "The app's screens")
- [x] Two panes with the phone turned sideways (apps/mobile/src/state/layout.ts)
- [x] Conversation from the transcript, file links, images, optimistic "enviando…" bubble (docs/phone.md:137)
- [x] Answer with text, photo, file, slash command or dictation (docs/phone.md:174, docs/phone.md:183)
- [x] Dictation through the computer's engine where the browser cannot listen (crates/hangar-core/src/phone.rs `dictate_reply`)
- [x] `hangar` blocks drawn, answers to background tasks folded, and cards for the captures and the pull request, on both the phone and the desktop (apps/mobile/src/lib/blocks.ts, crates/hangar-next/src/app/chat_work.rs)
- [x] Terminal keys to answer a prompt, and the terminal screen (docs/phone.md:321)
- [x] Account question answered with a button (docs/phone.md:306)
- [x] Files, ripgrep search, edit and save, definitions, branch changes, commits and diffs (docs/phone.md:223, docs/phone.md:252)
- [x] Start a session, a worktree or a free chat; rename, pause, mark unread, close (docs/phone.md:269, src/app.rs:4301)
- [x] Notices panel with "avisos del teléfono", mark all read, empty list (docs/phone.md:341, src/app.rs:4320)
- [x] Notices with the phone's app closed, encrypted for each phone and dropped when he read them on the computer (docs/phone.md "With the app closed", crates/hangar-core/src/push.rs)
- [x] "Mi computadora", an agent in the home folder first on the list, and the files any agent names by their whole path handed over (docs/phone.md "Mi computadora", crates/hangar-core/src/evidence.rs `downloads`)
- [x] The agent's controls: stop, model, effort, permission mode, another account and fork (docs/phone.md "Controlling the agent", crates/hangar-core/src/permission_mode.rs)
- [x] Face ID to open the app, checked by the server (docs/phone.md "Face ID", crates/hangar-core/src/unlock.rs)
- [x] The terminal live with its colours, a line box, and empty terminals from the phone (docs/phone.md "The terminal", crates/hangar-core/src/terminal/drawn.rs)
- [x] Not on the phone by design: sidebar and panel modes, tab strip, font size, full screen, VS Code, adding a repo, project icons (docs/phone.md:354)

## Accounts

- [x] `hangar accounts` lists GitHub credentials; each worktree finds the account that sees its repo, so every PR badge works (README.md:459) Shared hangar-core and hangard logic.
- [x] gh accounts on Windows: `%AppData%\GitHub CLI` and `~/.config/gh-<name>` (Windows only) (docs/windows.md:58)
- [x] Claude account per session: an agent sees only sessions of its own account; free chats per profile (docs/agent-control.md:128)
- [x] Windows: `~/.claude-cli.sh` or `~/.claude-accounts.json` pick the account per folder (Windows only) (docs/windows.md:51)

## Settings in config.json

- [x] `repos`, `workspaces_dir`, `command`, `font`, `expanded`, `icons`, `ticket_links`, `views`, `filters`, `panes`, `phone`, `voice`, `chats_dir` (crates/hangar-core/src/config.rs:174) hangar-next reads them through `local::Reader` every few seconds; `font` now sets the terminal's family and size.
- [x] Pane record: `id`, `cwd`, `name`, `paused`, `unread`, `claude_session`, `chatting`, `links` (`attached`, `found`, `read`) (crates/hangar-core/src/config.rs:9)
- [x] View record: `name`, `project`, `states`, `unread`, `sort`, `group`, `hide_default_branch`, `hide_detached`, `only_waiting` (crates/hangar-core/src/config.rs:61)
- [x] Phone: `enabled`, `port`, `token`; voice: `binary`, `model`, `language` (crates/hangar-core/src/config.rs:96, crates/hangar-core/src/config.rs:125) Read and written by hangard.
- [x] Environment `HANGAR_SHIFT_ENTER` (src/app.rs:6910)

## CLI-driven UI actions

These change what the window shows and must reach whichever client is attached.

In hangar-next, `crates/hangar-next/src/app/cli.rs` takes them in turns and
`app/ui_tests_cli.rs` drives `show`, `open` at a line, `diff`, `diff --branch`, `shot --view
files`, `filter` and `view --save`; `hangar new` showing the session, `close` and the sidebar
commands are hangard's e2e tests (`crates/hangard/tests/e2e.rs`).

- [x] `hangar show <id|query> [--wait secs]` puts a session on screen, taking turns; the user's clicks win (src/main.rs:52, docs/agent-control.md:114)
- [x] `hangar next` shows the session that most needs you (src/main.rs:54)
- [x] `hangar open <id|query> <file[:line]>` shows a session with a file open (src/main.rs:82)
- [x] `hangar diff <id|query> [file] [--branch]` shows its changes or the branch (src/main.rs:84)
- [x] `hangar filter [--state a,b] [--unread] [--waiting] [--project p] [--sort s] [--group g] [--hide-default] [--hide-detached]`, no option clears (src/main.rs:87)
- [x] `hangar view <name> [--save]` applies or saves a view (src/main.rs:90)
- [x] `hangar shot [png]` photographs the window (src/main.rs:46)
- [x] `hangar new ... [--background]` opens a session and shows it unless `--background` (src/main.rs:60)
- [x] `hangar lid on|off`, `hangar icon`, `hangar pause|resume`, `hangar mark`, `hangar rename-session`, `hangar close-session`, `hangar update`, `hangar add-project`, `hangar remove-project` all update the sidebar (src/main.rs:64)
- [x] `hangar rename <name>` from inside a pane renames it within half a second (src/main.rs:33)
- [x] `hangar close [--worktree [--force]]` closes the pane after a short grace, answering ok or refused (src/main.rs:38, src/app.rs:6451)

## Not UI

The daemon, not the client, must keep these so nothing outside the window breaks.

Checked against hangard: status, session ids, renames, closes, control requests with the
account check, links, PR lookups, the phone, the lid and the start scripts run in its e2e tests;
the launch queue and the state guess are `Launching` and `pane` rules in hangar-core, unit
tested. `accounts/<pane-id>` is written by the `hangar` command itself and read by hangard on
wake. Avatars stay in `~/.cache/hangar/icons` (`crates/hangar-next/src/local.rs`).

- [x] `~/.local/state/hangar/status/<pane-id>` from `hangar status`, read twice a second; the hooks in docs/hooks.md write it (docs/hooks.md:19)
- [x] `claude-session/<pane-id>` from `hangar session-id`, used to resume the same conversation (docs/hooks.md:131)
- [x] `rename/<pane-id>`, `close/<pane-id>` and `close-reply/<pane-id>` (README.md:750)
- [x] Automatic names from the first prompt, preferring a ticket key or `#45`, never overwriting a set name (docs/hooks.md:109)
- [x] Control channel `control/sessions.json` (on change and every 5 seconds), `requests/`, `replies/`, `accounts/<pane-id>`; account filtering of requests (README.md:760, src/app.rs:4438)
- [x] Launch queue that types `--prompt` once Claude is ready (src/app.rs:4915)
- [x] Link collection from transcripts every 5 seconds plus `hangar link` (src/app.rs:53, crates/hangar-core/src/session_links.rs)
- [x] Git rescan every 4 seconds and PR lookups every 90 seconds (src/app.rs:48)
- [x] State guessed from screen activity when hooks are missing, with hysteresis (src/pane.rs:538)
- [x] Phone server on `127.0.0.1:4477`, its routes and token, and the actions it queues (docs/phone.md:66, src/app.rs:4291)
- [x] Config written atomically in the same format, sessions start asleep (docs/daemon.md:36)
- [x] Per-session start scripts under `~/.local/state/hangar/start` and the wrapper that picks the account (docs/windows.md:47)
- [x] Stay-awake inhibitor held by a long-lived process (src/awake.rs:1)
- [x] Clipboard images and sent files under the state folder, avatars in `~/.cache/hangar/icons` (README.md:766)
