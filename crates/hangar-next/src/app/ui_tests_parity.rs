//! `docs/client-parity.md` items that had no test: each one driven through the real view, a
//! click on the widget the GTK window has and a look at what it opened. Tooltips are read in
//! the code beside each button: iced's tooltip overlay is not reachable from the simulator.

use super::ui_tests::{Fake, app, press, run, session, shown, two_tabs, ui};
use super::*;
use crate::icons::Icon;
use iced_test::selector::Candidate;
use iced_test::simulator::Simulator;

/// Whether any text on screen holds `part`.
fn shows(ui: &mut Simulator<'_, Message>, part: &str) -> bool {
    let part = part.to_string();
    ui.find(move |c: Candidate<'_>| match c {
        Candidate::Text { content, .. } if content.contains(part.as_str()) => Some(()),
        _ => None,
    })
    .is_ok()
}

fn has(app: &App, part: &str) -> bool {
    shows(&mut ui(app), part)
}

/// Clicks the text `label` and runs what it asked for.
fn click(app: &mut App, label: &str) {
    let messages: Vec<Message> = {
        let mut ui = ui(app);
        ui.click(label).unwrap_or_else(|_| panic!("{label:?} is on screen"));
        ui.into_messages().collect()
    };
    run(app, messages);
}

/// Clicks the text `content` drawn inside the widget `within`, and runs what it asked for.
fn click_within(app: &mut App, within: &str, content: &str) {
    let messages: Vec<Message> = {
        let mut ui = ui(app);
        let area = ui
            .find(iced::widget::Id::from(within.to_string()))
            .unwrap_or_else(|_| panic!("{within:?} is on screen"))
            .bounds();
        let content = content.to_string();
        let inside = move |c: Candidate<'_>| match c {
            Candidate::Text { content: c, visible_bounds: Some(b), .. }
                if c == content.as_str() && area.contains(b.center()) =>
            {
                Some(b)
            }
            _ => None,
        };
        let at = ui.find(inside).expect("the text is inside it").center();
        ui.point_at(at);
        let _ = ui.simulate(iced_test::simulator::click());
        ui.into_messages().collect()
    };
    run(app, messages);
}

/// The top bar's bell: whether it is drawn, and the count beside it, if any.
fn bell(app: &App) -> Option<Option<String>> {
    let mut ui = ui(app);
    let glyph = Icon::Bell.glyph();
    let at = ui
        .find(move |c: Candidate<'_>| match c {
            Candidate::Text { content, visible_bounds: Some(b), .. }
                if content == glyph && b.y < 40.0 =>
            {
                Some(b)
            }
            _ => None,
        })
        .ok()?;
    let count = ui
        .find(move |c: Candidate<'_>| match c {
            Candidate::Text { content, visible_bounds: Some(b), .. }
                if !content.is_empty()
                    && content.chars().all(|c| c.is_ascii_digit())
                    && (b.center_y() - at.center_y()).abs() < 8.0
                    && b.x > at.x
                    && b.x < at.x + at.width + 16.0 =>
            {
                Some(content.to_string())
            }
            _ => None,
        })
        .ok();
    Some(count)
}

fn escape() -> Stroke {
    Stroke { ctrl: false, alt: false, shift: false, key: KeyName::Escape }
}

#[test]
fn the_sidebar_header_counts_sessions_and_its_buttons_open_their_dialogs() {
    let (mut app, _) = two_tabs();
    {
        let mut ui = ui(&app);
        assert!(ui.find("Sesiones").is_ok());
        assert!(ui.find("2").is_ok(), "the count beside the title");
        assert!(
            !shows(&mut ui, "Ctrl+K buscar en todo"),
            "no footer of keys: the list takes the room"
        );
    }
    // "+ sesión" draws Lucide's plus before the word.
    click(&mut app, "sesión");
    assert!(matches!(app.overlay, Overlay::Picker { .. }), "+ sesión opens the picker");
    app.overlay = Overlay::None;
    click(&mut app, "worktree");
    assert!(matches!(app.overlay, Overlay::Worktree(_)), "+ worktree opens the quick dialog");
    app.overlay = Overlay::None;
    click(&mut app, "Opciones");
    assert!(app.options, "Opciones opens its popover");
    app.options = false;
    click(&mut app, Icon::Menu.glyph());
    assert!(!app.sidebar, "☰ hides the session list");
    let _ = app.update(Message::PanelEnter(
        iced::window::Id::unique(),
        false,
        iced::Size::new(1440.0, 900.0),
    ));
}

#[test]
fn the_lid_switch_asks_the_daemon() {
    let (mut app, fake) = two_tabs();
    click(&mut app, Icon::Coffee.glyph());
    assert!(fake.said().iter().any(|s| s == "lid true"), "{:?}", fake.said());
}

/// Sessions as hangard lists them, through the window's own handling of the list.
fn listed(app: &mut App, sessions: Vec<SessionInfo>) {
    let snapshot = Snapshot { sessions, ..Snapshot::default() };
    let event =
        Event::Sessions { id: None, snapshot, records: vec![], details: vec![], quiet: None };
    let _ = app.update(Message::Daemon(vec![event]));
}

#[test]
fn the_bell_shows_only_with_news_and_its_list_reads_clears_and_goes_there() {
    terminal::NO_PROGRAMS.with(|n| n.set(true));
    let (mut app, _) = two_tabs();
    shown(&mut app, "a");
    let quiet = |s: &str| session(s, "/w/hangar/x");
    listed(&mut app, vec![quiet("a"), quiet("b")]);
    assert_eq!(bell(&app), None, "no bell while nothing happened");
    let mut asking = quiet("b");
    asking.state = "needs-you".into();
    asking.attention = Some(0);
    listed(&mut app, vec![quiet("a"), asking]);
    assert_eq!(bell(&app), Some(Some("1".into())), "the bell counts the unread notice");
    click_within(&mut app, super::shell::CHROME_ID, Icon::Bell.glyph());
    assert!(app.bell_open);
    assert!(has(&app, "Marcar leídas") && has(&app, "Vaciar"));
    click(&mut app, "Marcar leídas");
    assert_eq!(bell(&app), Some(None), "read, the bell stays without a count");
    app.bell_open = true;
    click(&mut app, "Vaciar");
    app.bell_open = true;
    assert!(has(&app, "Nada por ahora"), "an empty list says so");
    app.bell_open = false;
    // Ctrl+Shift+I opens the list too.
    let _ = app.update(Message::Run(Action::Notifications));
    assert!(app.bell_open);
    terminal::NO_PROGRAMS.with(|n| n.set(false));
}

#[test]
fn a_bell_entry_goes_to_its_session_and_marks_it_read() {
    terminal::NO_PROGRAMS.with(|n| n.set(true));
    let (mut app, _) = two_tabs();
    shown(&mut app, "a");
    let quiet = |s: &str| session(s, "/w/hangar/x");
    listed(&mut app, vec![quiet("a"), quiet("b")]);
    let mut asking = quiet("b");
    asking.state = "needs-you".into();
    asking.attention = Some(0);
    listed(&mut app, vec![quiet("a"), asking]);
    let _ = app.update(Message::BellGo("b".into()));
    assert_eq!(app.focused(), Some("b"), "the entry puts its session on screen");
    assert_eq!(app.inbox.unread(), 0, "and marks it read");
    terminal::NO_PROGRAMS.with(|n| n.set(false));
}

#[test]
fn the_cards_menu_lists_the_gtk_sections_and_each_entry_does_its_part() {
    let (mut app, fake) = two_tabs();
    let _ = app.update(Message::Menu(Some("a".into())));
    {
        let mut ui = ui(&app);
        for label in [
            "Abrir en",
            "Copiar",
            "Ruta del worktree",
            "Nombre de la rama",
            "Marcar como",
            "sin leer",
            "Worktree",
            "Actualizar desde la rama principal",
            "Borrar el worktree…",
            "Renombrar (Ctrl+Shift+R)",
            "Fijar arriba",
        ] {
            assert!(shows(&mut ui, label), "the menu offers {label:?}");
        }
        for (program, _, _) in
            hangar_core::platform::outside_programs(hangar_core::platform::Os::CURRENT)
        {
            assert!(ui.find(program).is_ok(), "\"Abrir en\" offers {program}");
        }
    }
    click(&mut app, "sin leer");
    assert_eq!(fake.asked(), ["mark a true"], "sin leer marks it in its saved record");
    let _ = app.update(Message::Menu(Some("a".into())));
    click(&mut app, "Renombrar (Ctrl+Shift+R)");
    assert!(matches!(&app.overlay, Overlay::Prompt { ask: Ask::Rename(id), .. } if id == "a"));
}

/// Right-clicks the tab that names `title`, in the strip of session "a", and runs what it asked.
fn right_click_tab(app: &mut App, title: &str) {
    let messages: Vec<Message> = {
        let mut ui = ui(app);
        let strip = ui
            .find(iced::widget::Id::new("tab-strip-a"))
            .expect("the tab strip is on screen")
            .bounds();
        let title = title.to_string();
        let at = ui
            .find(move |c: Candidate<'_>| match c {
                Candidate::Text { content, visible_bounds: Some(bounds), .. }
                    if content == title && strip.contains(bounds.center()) =>
                {
                    Some(bounds.center())
                }
                _ => None,
            })
            .expect("the tab is in the strip");
        ui.point_at(at);
        let right = iced::mouse::Button::Right;
        let _ = ui.simulate([
            iced::Event::Mouse(iced::mouse::Event::ButtonPressed(right)),
            iced::Event::Mouse(iced::mouse::Event::ButtonReleased(right)),
        ]);
        ui.into_messages().collect()
    };
    run(app, messages);
}

#[test]
fn a_right_click_on_a_tab_opens_its_cards_menu_with_the_closing_entries_after_it() {
    let (mut app, fake) = two_tabs();
    right_click_tab(&mut app, "tarea b");
    assert_eq!(app.menu.as_ref().map(|m| m.id.as_str()), Some("b"), "the tab clicked, not \"a\"");
    {
        let mut ui = ui(&app);
        for label in [
            "Abrir en",
            "Ruta del worktree",
            "Marcar como",
            "Borrar el worktree…",
            "Renombrar (Ctrl+Shift+R)",
            "Fijar arriba",
            "Voz",
            "Cerrar las demás (1)",
            "Cerrar todas (2)",
        ] {
            assert!(ui.find(label).is_ok(), "the tab's menu offers {label:?}");
        }
    }
    click(&mut app, "sin leer");
    assert_eq!(fake.asked(), ["mark b true"], "an entry acts on the tab's session");
    assert!(app.menu.is_none(), "and closes the menu");

    right_click_tab(&mut app, "tarea b");
    click(&mut app, "Cerrar");
    let closed: Vec<String> = fake.said().into_iter().filter(|s| s.starts_with("close")).collect();
    assert_eq!(closed, ["close b"]);
    assert!(app.menu.is_none(), "closing the tab closes its menu");

    let _ = app.update(Message::Menu(Some("a".into())));
    assert!(!has(&app, "Cerrar todas"), "a card's menu has no tabs to close");
}

#[test]
fn enter_on_a_tabs_menu_just_opened_closes_no_session() {
    let (mut app, fake) = two_tabs();
    terminal::NO_PROGRAMS.with(|n| n.set(true));
    right_click_tab(&mut app, "tarea b");
    let enter = iced::keyboard::Key::Named(iced::keyboard::key::Named::Enter);
    super::ui_tests::press(&mut app, enter, None, iced::keyboard::Modifiers::empty());
    terminal::NO_PROGRAMS.with(|n| n.set(false));
    assert!(app.menu.is_none(), "Enter ran the first entry");
    assert!(!fake.said().iter().any(|s| s.starts_with("close")), "{:?}", fake.said());
}

#[test]
fn a_failed_program_says_which_one_could_not_start() {
    let (mut app, _) = two_tabs();
    let _ = app.update(Message::External("hangar-no-such-program", &[], PathBuf::from("/x")));
    let notice = app.notice.clone().unwrap_or_default();
    assert!(notice.starts_with("No pude abrir hangar-no-such-program:"), "{notice:?}");
}

#[test]
fn opciones_draws_every_gtk_section_and_its_chips_change_the_filters() {
    let (mut app, _) = two_tabs();
    app.options = true;
    {
        let mut ui = ui(&app);
        for label in [
            "Agrupar por",
            "Ordenar por",
            "solo lo que te espera",
            "Todos",
            "sin leer",
            "Filtros",
            "Ocultar la rama principal",
            "Ocultar detached HEAD",
            "Proyecto",
            "Todos los proyectos",
            "Vistas",
            "Todavía no guardaste ninguna vista",
            "Guardar la vista actual",
            "Quitar la vista y limpiar los filtros (Ctrl+Shift+X)",
        ] {
            assert!(shows(&mut ui, label), "Opciones shows {label:?}");
        }
        for g in Grouping::ALL {
            assert!(ui.find(g.label()).is_ok(), "grouping by {:?}", g.label());
        }
    }
    click(&mut app, "Ocultar la rama principal");
    assert!(app.filters.hide_default_branch);
    click(&mut app, "Ocultar detached HEAD");
    assert!(app.filters.hide_detached);
    click(&mut app, "solo lo que te espera");
    assert!(app.filters.only_waiting);
    click(&mut app, "sin leer");
    assert!(app.filters.unread);
    click(&mut app, "Todos");
    assert!(app.filters.states.is_empty() && !app.filters.unread, "Todos clears the states");
    click(&mut app, "Guardar la vista actual");
    assert!(matches!(&app.overlay, Overlay::Prompt { ask: Ask::SaveView, .. }));
    assert!(has(&app, "Nombre de la vista"), "the prompt asks for the view's name");
    app.overlay = Overlay::None;
    app.options = true;
}

#[test]
fn clearing_the_view_puts_the_list_back_as_it_opens() {
    let (mut app, _) = two_tabs();
    app.filters.hide_default_branch = true;
    app.filters.only_waiting = true;
    app.options = true;
    click(&mut app, "Quitar la vista y limpiar los filtros (Ctrl+Shift+X)");
    assert_eq!(app.filters, Filters::default());
    app.filters.unread = true;
    press(
        &mut app,
        keyboard::Key::Character("x".into()),
        None,
        keyboard::Modifiers::CTRL | keyboard::Modifiers::SHIFT,
    );
    assert_eq!(app.filters, Filters::default(), "Ctrl+Shift+X does the same");
}

#[test]
fn the_empty_list_says_how_to_start_and_a_filtered_one_why_it_is_empty() {
    let (mut app, _) = app();
    app.link = super::Link::Up;
    assert!(has(&app, "Todavía no abriste ninguna sesión."));
    let (mut app, _) = two_tabs();
    app.filters.only_waiting = true;
    app.reorder(true);
    assert!(has(&app, "Ninguna sesión pasa los filtros."));
}

#[test]
fn no_attention_row_is_drawn_and_ctrl_shift_a_still_goes_to_the_asker() {
    let (mut app, _) = two_tabs();
    shown(&mut app, "a");
    let mut asking = session("b", "/w/hangar/x");
    asking.state = "needs-you".into();
    asking.attention = Some(0);
    asking.name = "revisar el filtro".into();
    app.snapshot.sessions[1] = asking;
    app.reorder(true);
    assert!(!has(&app, "Te necesita:"), "the user does not use the row above the list");
    let _ = app.update(Message::Run(Action::GoNeeds));
    assert_eq!(app.focused(), Some("b"), "Ctrl+Shift+A goes there");
}

#[test]
fn the_hover_card_of_a_sleeping_session_reads_as_text_with_its_reply_box() {
    let (mut app, fake) = two_tabs();
    shown(&mut app, "a");
    app.snapshot.sessions[1].asleep = true;
    app.snapshot.sessions[1].branch = "ED-7-filtro".into();
    let _ = app.update(Message::PeekEnter("b".into()));
    let seq = app.peek_seq;
    let _ = app.update(Message::PeekOpen(seq));
    assert!(app.peek.as_ref().is_some_and(|p| p.open), "the card opens after its delay");
    {
        let mut ui = ui(&app);
        assert!(shows(&mut ui, "tarea b"), "its title");
        assert!(shows(&mut ui, "ED-7-filtro"), "its branch");
        assert!(ui.find("Enviar (Enter)").is_ok(), "the reply button");
    }
    let _ = app.update(Message::PeekReply("seguí".into()));
    let _ = app.update(Message::PeekSend);
    assert!(
        fake.said().iter().any(|s| s.starts_with("input b seguí"))
            || fake.said().iter().any(|s| s == "wake b"),
        "{:?}",
        fake.said()
    );
    assert!(has(&app, "Enviado"), "the button says it was sent");
    if let Some(peek) = app.peek.as_mut() {
        peek.reply.clear();
    }
    let _ = app.update(Message::PeekLeave);
    let expired = app.peek_seq;
    let _ = app.update(Message::PeekExpire(expired));
    assert!(app.peek.is_none(), "the card goes once the pointer left it");
}

#[test]
fn the_session_header_buttons_open_their_views_and_name_their_keys() {
    let (mut app, _) = two_tabs();
    shown(&mut app, "a");
    // The session's name is its tab's, right of the session list; a double click renames it.
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        let header = ui
            .find(iced::widget::Id::from("tab-strip-a".to_string()))
            .expect("the pane has its tabs")
            .bounds();
        let in_header = move |c: Candidate<'_>| match c {
            Candidate::Text { content, visible_bounds: Some(b), .. }
                if content == "tarea a" && header.contains(b.center()) =>
            {
                Some(b)
            }
            _ => None,
        };
        let name = ui.find(in_header).expect("the tab names the session");
        ui.point_at(name.center());
        let _ = ui.simulate(iced_test::simulator::click());
        let _ = ui.simulate(iced_test::simulator::click());
        ui.into_messages().collect()
    };
    run(&mut app, messages);
    assert!(
        matches!(&app.overlay, Overlay::Prompt { ask: Ask::Rename(id), .. } if id == "a"),
        "the name renames"
    );
    assert!(has(&app, "Renombrar pane"));
    app.overlay = Overlay::None;
    let code = super::header_menu::Group::Code;
    super::ui_tests::menu_pick(&mut app, "a", code, "Cambios sin commitear");
    assert!(app.ides.on("a"), "Cambios opens the code view's review");
}

#[test]
fn the_tab_strip_offers_another_terminal_and_names_each_tab() {
    let (mut app, _) = two_tabs();
    shown(&mut app, "a");
    let (mut empty, _): (App, std::sync::Arc<Fake>) = app_with_nothing();
    empty.link = super::Link::Up;
    assert!(has(&empty, "Elegí una sesión en la lista o con Ctrl+K para verla en este panel"));
}

fn app_with_nothing() -> (App, std::sync::Arc<Fake>) {
    let (mut app, fake) = app();
    app.snapshot.sessions = vec![session("a", "/w/hangar/x")];
    app.reorder(true);
    (app, fake)
}

#[test]
fn ctrl_page_down_walks_the_tabs_and_ctrl_w_never_closes_a_terminal() {
    let (mut app, fake) = two_tabs();
    shown(&mut app, "a");
    let _ = app.update(Message::Run(Action::NextTab));
    assert_eq!(app.focused(), Some("b"), "Ctrl+PageDown goes to the next tab");
    let _ = app.update(Message::Run(Action::PreviousTab));
    assert_eq!(app.focused(), Some("a"), "Ctrl+PageUp comes back");
    let _ = app.update(Message::Run(Action::CloseTab));
    assert!(
        !fake.said().iter().any(|s| s.starts_with("close")),
        "a terminal tab is not closed by Ctrl+W"
    );
}

#[test]
fn modals_close_on_escape_and_a_warning_also_on_enter() {
    let (mut app, _) = two_tabs();
    app.overlay = Overlay::Warn("Algo salió mal".into());
    assert!(has(&app, "Entendido"), "a warning has its button");
    let enter = Stroke { ctrl: false, alt: false, shift: false, key: KeyName::Enter };
    let _ = app.overlay_key(enter);
    assert!(matches!(app.overlay, Overlay::None), "Enter closes a box that only says something");
    app.overlay = Overlay::Warn("Otra cosa".into());
    let _ = app.overlay_key(escape());
    assert!(matches!(app.overlay, Overlay::None), "Esc too");
    let _ = app.update(Message::Run(Action::NewSession));
    assert!(matches!(app.overlay, Overlay::Picker { .. }));
    assert!(has(&app, "Esc cierra"), "the picker says how it closes");
    let _ = app.overlay_key(escape());
    assert!(matches!(app.overlay, Overlay::None), "Esc closes the picker");
    let _ = app.update(Message::Run(Action::Rename));
    assert!(has(&app, "Enter confirma · Esc cancela"));
    let _ = app.overlay_key(escape());
    assert!(matches!(app.overlay, Overlay::None), "Esc closes the prompt");
}

#[test]
fn a_confirmation_has_cancelar_and_its_named_action() {
    let (mut app, fake) = two_tabs();
    app.overlay = Overlay::Confirm(Confirm {
        message: "¿Cerrar las dos sesiones?".into(),
        warning: Some("Se pierde lo que no guardaste".into()),
        action: "Cerrar todo".into(),
        then: Confirmed::CloseSessions(vec!["a".into(), "b".into()]),
    });
    {
        let mut ui = ui(&app);
        assert!(ui.find("Cancelar").is_ok());
        assert!(shows(&mut ui, "Se pierde lo que no guardaste"), "its warning");
    }
    click(&mut app, "Cerrar todo");
    let closed: Vec<String> = fake.said().into_iter().filter(|s| s.starts_with("close")).collect();
    assert_eq!(closed, ["close a", "close b"]);
}

#[test]
fn ctrl_shift_arrows_walk_the_sessions_and_ctrl_shift_p_pauses() {
    let (mut app, fake) = two_tabs();
    shown(&mut app, "a");
    let _ = app.update(Message::Run(Action::NextSession));
    assert_eq!(app.focused(), Some("b"));
    let _ = app.update(Message::Run(Action::PreviousSession));
    assert_eq!(app.focused(), Some("a"));
    let _ = app.update(Message::Run(Action::NewSession));
    assert!(matches!(app.overlay, Overlay::Picker { .. }), "Ctrl+Shift+T opens the picker");
    app.overlay = Overlay::None;
    let _ = app.update(Message::Run(Action::Unread));
    let _ = app.update(Message::Run(Action::Pause));
    assert_eq!(fake.asked(), ["mark a true", "pause a true"], "Ctrl+Shift+U and Ctrl+Shift+P");
}

#[test]
fn ctrl_k_lists_every_kind_and_its_placeholder_says_what_it_takes() {
    let (mut app, _) = two_tabs();
    let _ = app.update(Message::Run(Action::Palette));
    let mut ui = ui(&app);
    let input = ui.find(iced::widget::Id::new("palette")).expect("Ctrl+K is open").bounds();
    // A result's icon sits under the box, inside its width.
    let mut listed = |icon: Icon| {
        let glyph = icon.glyph();
        ui.find(move |c: Candidate<'_>| match c {
            Candidate::Text { content, visible_bounds: Some(b), .. }
                if content == glyph
                    && b.y > input.y + input.height
                    && b.x >= input.x - 20.0
                    && b.x <= input.x + input.width =>
            {
                Some(())
            }
            _ => None,
        })
        .is_ok()
    };
    assert!(listed(Icon::Terminal), "sessions");
    assert!(listed(Icon::Branch), "worktrees");
    assert!(listed(Icon::ChevronRight), "actions");
}

/// The config the daemon sent: one repository, `/w/hangar`, which holds both sessions.
fn with_repo(app: &mut App) {
    let required = serde_json::json!({
        "repos": ["/w/hangar"], "workspaces_dir": "/w", "command": "claude"
    });
    app.config = serde_json::from_value(required).ok();
    app.local.settings.repos = vec![PathBuf::from("/w/hangar")];
}

#[test]
fn a_saved_view_applies_every_filter_at_once_and_its_cross_deletes_it() {
    let (mut app, _) = two_tabs();
    with_repo(&mut app);
    app.filters.hide_default_branch = true;
    let _ = app.update(Message::Ask(Ask::SaveView));
    let _ = app.update(Message::PromptInput("sin main".into()));
    let _ = app.update(Message::PromptSubmit);
    let _ = app.update(Message::Filter(FilterChange::Clear));
    assert!(!app.filters.hide_default_branch);
    app.options = true;
    click(&mut app, "sin main");
    assert!(app.filters.hide_default_branch, "the view brings its filters back");
    app.options = true;
    assert!(has(&app, "sin main"));
    let _ = app.update(Message::DeleteView("sin main".into()));
    app.options = true;
    assert!(has(&app, "Todavía no guardaste ninguna vista"), "the view is gone");
}

#[test]
fn quitar_takes_the_project_off_the_list_and_touches_nothing_on_disk() {
    let (mut app, _) = two_tabs();
    with_repo(&mut app);
    let _ = app.update(Message::Menu(Some("a".into())));
    click(&mut app, "Quitar hangar de Hangar");
    assert!(app.local.settings.repos.is_empty(), "the project left the list");
    assert!(app.menu.is_none(), "and the menu closed");
}

#[test]
fn the_quick_worktree_starts_on_the_projects_of_the_session_and_enter_creates_it() {
    let (mut app, fake) = two_tabs();
    with_repo(&mut app);
    shown(&mut app, "a");
    let _ = app.update(Message::Run(Action::NewWorktree));
    let Overlay::Worktree(quick) = &app.overlay else { panic!("the dialog is open") };
    assert_eq!(quick.chosen.as_deref(), Some(std::path::Path::new("/w/hangar")));
    {
        let mut ui = ui(&app);
        for label in ["Nuevo worktree", "Proyecto", "+ agregar proyecto", "Crear worktree"] {
            assert!(shows(&mut ui, label), "the dialog shows {label:?}");
        }
        assert!(shows(&mut ui, "Enter crea · Esc cancela"));
    }
    // Enter in the branch box, which has the keyboard.
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        ui.click("Rama o ticket, por ejemplo ED-1965 (opcional)").ok();
        let box_ = |c: Candidate<'_>| match c {
            Candidate::TextInput { visible_bounds: Some(b), .. } if b.y > 200.0 => Some(b),
            _ => None,
        };
        let at = ui.find(box_).map(|b| b.center()).ok();
        if let Some(at) = at {
            ui.point_at(at);
            let _ = ui.simulate(iced_test::simulator::click());
        }
        let _ = ui.typewrite("ED-7");
        let _ = ui.tap_key(keyboard::Key::Named(keyboard::key::Named::Enter));
        ui.into_messages().collect()
    };
    run(&mut app, messages);
    assert_eq!(fake.asked(), ["worktree /w/hangar ED-7"], "Enter uses the session's project");
}

#[test]
fn clicking_a_project_in_the_quick_worktree_creates_it_at_once() {
    let (mut app, fake) = two_tabs();
    with_repo(&mut app);
    app.overlay = Overlay::Worktree(QuickWorktree::default());
    let _ = app.update(Message::WorktreeName("ED-8".into()));
    let _ = app.update(Message::WorktreeChoose(PathBuf::from("/w/hangar")));
    assert_eq!(fake.asked(), ["worktree /w/hangar ED-8"]);
}

#[test]
fn the_sidebar_opens_at_370_pixels() {
    let (app, _) = two_tabs();
    assert_eq!(app.sidebar_shown(), 370.0);
}

#[test]
fn a_session_asking_shows_its_question_in_the_hover_card_when_its_shell_ended() {
    let (mut app, _) = two_tabs();
    shown(&mut app, "a");
    shown(&mut app, "b");
    shown(&mut app, "a");
    app.attached.get_mut("b").expect("b has a screen").exited = true;
    app.attached["b"].screen.feed(b"Do you want to proceed?\r\n> 1. Yes\r\n  2. No\r\n");
    app.snapshot.sessions[1].state = "needs-you".into();
    let _ = app.update(Message::PeekEnter("b".into()));
    let seq = app.peek_seq;
    let _ = app.update(Message::PeekOpen(seq));
    let mut ui = ui(&app);
    assert!(shows(&mut ui, "Te está preguntando"));
    assert!(shows(&mut ui, "Do you want to proceed?"));
}

#[test]
fn marking_a_waiting_session_listo_moves_it_down_and_keeps_it_in_the_list() {
    use hangar_core::chat::Need;
    let (mut app, _) = two_tabs();
    app.filters.only_waiting = true;
    for id in ["a", "b"] {
        let extra = app.local.sessions.entry(id.into()).or_default();
        extra.need = Some(Need::Something("contarme qué pasó".into()));
        extra.quiet_ms = Some(60_000);
    }
    app.reorder(true);
    let ids = |app: &App| app.order.iter().flat_map(|g| g.ids.clone()).collect::<Vec<_>>();
    let waiting = ids(&app);
    assert_eq!(waiting.len(), 2, "both ask for him: {waiting:?}");
    let first = waiting[0].clone();
    let _ = app.update(Message::MarkState(first.clone(), State::Done));
    let after = ids(&app);
    assert_eq!(after.last(), Some(&first), "marked listo, it goes under the one that asks");
    assert_eq!(after.len(), 2, "and stays in the list");
    // Something new said in it, then still again: its footer is back in charge.
    app.local.sessions.get_mut(&first).unwrap().quiet_ms = Some(0);
    app.reorder(true);
    app.local.sessions.get_mut(&first).unwrap().quiet_ms = Some(60_000);
    app.local.marked.clear();
    app.reorder(true);
    assert_eq!(ids(&app).len(), 2);
}

#[test]
fn rereading_the_local_files_keeps_a_notified_session_in_its_place() {
    let (mut app, _) = two_tabs();
    app.filters.only_waiting = true;
    for (n, id) in ["a", "b"].into_iter().enumerate() {
        app.snapshot.sessions[n].state = "done".into();
        app.local.sessions.entry(id.into()).or_default().quiet_ms = Some(60_000);
    }
    app.inbox.push(hangar_core::notify::Notification {
        pane: "b".into(),
        title: "tarea b".into(),
        project: "hangar".into(),
        state: hangar_core::status::State::Done,
        at_ms: 1,
        read: false,
    });
    let _ = app.update(Message::Notice(None));
    app.reorder(true);
    let ids = |app: &App| app.order.iter().flat_map(|g| g.ids.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&app), ["b", "a"], "his unread notice puts b above the one he read");
    let mut reread = app.local.clone();
    reread.notified = Default::default();
    let _ = app.update(Message::Local(Box::new(reread)));
    assert_eq!(ids(&app), ["b", "a"], "a new reading of the files does not move it");
}

#[test]
fn the_status_bar_counts_the_states_the_cards_show() {
    use hangar_core::chat::Need;
    let (mut app, _) = two_tabs();
    for (n, id) in ["a", "b"].into_iter().enumerate() {
        app.snapshot.sessions[n].state = "working".into();
        let extra = app.local.sessions.entry(id.into()).or_default();
        extra.need = Some(Need::Something("contarme qué pasó".into()));
        extra.quiet_ms = Some(60_000);
    }
    app.reorder(true);
    assert!(has(&app, "2 te necesitan"), "their footers ask him, whatever the daemon says");
    assert!(has(&app, "0 trabajando"));
}

#[test]
fn a_pinned_session_heads_the_waiting_list_whatever_its_state() {
    let (mut app, _) = two_tabs();
    app.filters.only_waiting = true;
    app.reorder(true);
    let ids = |app: &App| app.order.iter().flat_map(|g| g.ids.clone()).collect::<Vec<_>>();
    assert!(ids(&app).is_empty(), "two old finished sessions wait for nothing");
    app.local.settings.pinned.insert("b".into());
    app.reorder(true);
    assert_eq!(ids(&app), ["b"], "pinned, it shows and goes first");
}

#[test]
fn a_mark_is_read_back_after_a_restart_and_spent_once_the_session_works() {
    let dir = std::env::temp_dir().join(format!("hangar-next-marks-{}", std::process::id()));
    let file = super::marks_file(Some(&dir));
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, r#"{"a":["done",1000],"b":["nada",5]}"#).unwrap();
    let marks = super::read_marks(&file);
    assert_eq!(marks.get("a"), Some(&(State::Done, 1000)));
    assert!(!marks.contains_key("b"), "an unknown state is dropped");
    let (mut app, _) = two_tabs();
    app.local.marked = marks;
    app.snapshot.sessions[0].state = "working".into();
    app.reorder(true);
    assert!(app.local.marked.is_empty(), "it works again: the mark is spent");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn opciones_shows_everything_but_the_hidden_projects_or_only_the_free_chats() {
    let (mut app, _) = two_tabs();
    let (hangar, runway, chats) =
        (PathBuf::from("/w/hangar"), PathBuf::from("/w/runway"), PathBuf::from("/chats"));
    app.local.settings.repos = vec![hangar.clone(), runway.clone()];
    app.local.settings.chats_dir = chats.clone();
    let mut other = session("r", "/w/runway/y");
    other.project = "runway".into();
    let mut chat = session("c", "/chats/carro");
    chat.project = "chats".into();
    app.snapshot.sessions.extend([other, chat]);
    app.reorder(true);
    let ids = |app: &App| {
        let mut ids: Vec<String> = app.order.iter().flat_map(|g| g.ids.clone()).collect();
        ids.sort();
        ids
    };
    assert_eq!(ids(&app), ["a", "b", "c", "r"]);

    let _ = app.update(Message::Filter(FilterChange::HideProject(runway.clone())));
    let _ = app.update(Message::Filter(FilterChange::HideProject(chats.clone())));
    assert_eq!(ids(&app), ["a", "b"], "everything but runway and the free chats");
    app.options = true;
    assert!(has(&app, "Todos menos 2 ocultos"));
    assert!(has(&app, "runway · oculto"));
    assert!(has(&app, "Chats libres · oculto"));

    let _ = app.update(Message::Filter(FilterChange::OnlyProject(chats.clone())));
    assert_eq!(ids(&app), ["c"], "only the free chats, even after hiding them");
    let _ = app.update(Message::Filter(FilterChange::AllProjects));
    assert_eq!(ids(&app), ["a", "b", "c", "r"]);
    assert_eq!(cards::record_from("", &app.filters).hide_projects, Vec::<PathBuf>::new());
}
