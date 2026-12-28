//! "Ajustes" through the simulator: it opens from Ctrl+, and the palette, each change is
//! checked by the same rules as `hangar config`, applies at once where it can and is saved
//! through the daemon, and a broken `config.json` is said on screen.

use super::settings::{Msg, Section, field_id};
use super::ui_tests::{app, press, run, ui};
use super::*;
use hangar_client::Event;

fn with_config() -> (App, Arc<ui_tests::Fake>) {
    let (mut app, fake) = app();
    app.config = Some(hangar_core::config::Config::defaults());
    (app, fake)
}

fn open(app: &mut App, section: Section) {
    let _ = app.update(Message::Key(ctrl_comma()));
    let _ = app.update(Message::Settings(Msg::Section(section)));
}

fn ctrl_comma() -> keyboard::Event {
    let key = keyboard::Key::Character(",".into());
    keyboard::Event::KeyPressed {
        key: key.clone(),
        modified_key: key,
        physical_key: keyboard::key::Physical::Unidentified(
            keyboard::key::NativeCode::Unidentified,
        ),
        location: keyboard::Location::Standard,
        modifiers: keyboard::Modifiers::CTRL,
        text: None,
        repeat: false,
    }
}

fn click(app: &mut App, label: &str) {
    let messages: Vec<Message> = {
        let mut ui = ui(app);
        ui.click(label).unwrap_or_else(|_| panic!("{label} is on screen"));
        ui.into_messages().collect()
    };
    run(app, messages);
}

fn type_in(app: &mut App, key: &str, typed: &str) {
    let messages: Vec<Message> = {
        let mut ui = ui(app);
        ui.click(iced::widget::Id::from(field_id(key))).expect("the field is on screen");
        let _ = ui.typewrite(typed);
        ui.into_messages().collect()
    };
    run(app, messages);
}

fn shows(app: &App, text: &str) -> bool {
    ui(app).find(text).is_ok()
}

#[test]
fn ctrl_comma_and_the_palette_open_the_settings_and_esc_closes_them() {
    let (mut app, _) = with_config();
    let _ = app.update(Message::Key(ctrl_comma()));
    assert!(matches!(app.overlay, Overlay::Settings(_)));
    assert!(shows(&app, "Apariencia") && shows(&app, "Tema"));
    press(&mut app, keyboard::Key::Named(Named::Escape), None, keyboard::Modifiers::empty());
    assert!(matches!(app.overlay, Overlay::None));
    assert!(
        crate::quick::ACTIONS.iter().any(|(name, _, action)| *name == "Ajustes"
            && *action == Some(crate::keymap::Action::Settings)),
        "the palette lists it"
    );
}

#[test]
fn picking_the_light_theme_saves_it_and_repaints_the_window() {
    let (mut app, fake) = with_config();
    open(&mut app, Section::Appearance);
    let dark = app.palette.bg.base;
    let _ = app.update(Message::Settings(Msg::Pick("appearance.theme", "light".into())));
    assert_eq!(fake.saved().last().map(|c| c.theme.clone()), Some("light".into()));
    assert_ne!(app.palette.bg.base, dark, "the colours change at once");
    assert!(shows(&app, "Guardado: Tema, se ve al instante"));
}

#[test]
fn a_wrong_font_size_is_refused_under_its_field_and_nothing_is_saved() {
    let (mut app, fake) = with_config();
    open(&mut app, Section::Appearance);
    type_in(&mut app, "appearance.font_size", "x");
    let _ = app.update(Message::Settings(Msg::Commit("appearance.font_size")));
    assert!(fake.saved().is_empty(), "a refused value is not sent");
    let mut doc = serde_json::to_value(hangar_core::config::Config::defaults()).unwrap();
    let found = hangar_core::settings::find("appearance.font_size").unwrap();
    // The field starts with "11", and typing adds to it.
    let why = hangar_core::settings::set(&mut doc, &found, "11x").expect_err("not a size");
    assert!(shows(&app, &why), "the reason shows under the field: {why}");
    assert_eq!(app.config.as_ref().map(|c| c.font.as_str()), Some("JetBrains Mono 11"));

    let _ = app.update(Message::Settings(Msg::Draft("appearance.font_size", "14".into())));
    let _ = app.update(Message::Settings(Msg::Commit("appearance.font_size")));
    assert_eq!(fake.saved().last().map(|c| c.font.clone()), Some("JetBrains Mono 14".into()));
}

#[test]
fn an_agent_added_in_the_form_is_listed_and_can_be_removed() {
    let (mut app, fake) = with_config();
    open(&mut app, Section::Agents);
    for (field, value) in [
        (settings::AgentField::Id, "mio"),
        (settings::AgentField::Program, "mi-agente --rapido"),
        (settings::AgentField::Name, "Mi agente"),
    ] {
        let _ = app.update(Message::Settings(Msg::AgentField(field, value.into())));
    }
    click(&mut app, "Agregar agente");
    let saved = fake.saved().last().cloned().expect("it was saved");
    assert!(saved.agents.iter().any(|a| a.id == "mio"));
    assert!(shows(&app, "mi-agente --rapido · agregado · no está en el PATH"));

    let _ = app.update(Message::Settings(Msg::AgentRemove("mio".into())));
    assert!(fake.saved().last().is_some_and(|c| c.agents.iter().all(|a| a.id != "mio")));
}

#[test]
fn reset_asks_first_and_keeps_the_projects() {
    let (mut app, fake) = with_config();
    if let Some(config) = &mut app.config {
        config.theme = "light".into();
        config.repos = vec![PathBuf::from("/w/hangar")];
    }
    open(&mut app, Section::Advanced);
    click(&mut app, "Restablecer…");
    assert!(fake.saved().is_empty(), "the first click only asks");
    click(&mut app, "Restablecer los ajustes");
    let saved = fake.saved().last().cloned().expect("it was saved");
    assert_eq!(saved.theme, "", "the theme is back to the default");
    assert_eq!(saved.repos, vec![PathBuf::from("/w/hangar")], "the projects stay");
}

#[test]
fn the_phone_row_asks_for_the_pairing_screen() {
    let (mut app, _) = with_config();
    open(&mut app, Section::Phone);
    let messages: Vec<Message> = {
        let mut ui = ui(&app);
        ui.click("Conectar teléfono").expect("the one row of the section");
        ui.into_messages().collect()
    };
    assert!(messages.iter().any(|m| matches!(m, Message::ConnectPhone)));
}

#[test]
fn a_broken_config_json_is_said_on_the_screen_and_in_the_status_bar() {
    let (mut app, _) = with_config();
    let problem = "config.json, línea 3, columna 1 (theme): no es dark ni light".to_string();
    let _ = app.update(Message::Daemon(vec![Event::ConfigProblem(Some(problem.clone()))]));
    assert_eq!(app.notice.as_deref(), Some(problem.as_str()));
    open(&mut app, Section::Appearance);
    assert!(shows(&app, "config.json tiene un problema"));
    let _ = app.update(Message::Daemon(vec![Event::ConfigProblem(None)]));
    assert!(!shows(&app, "config.json tiene un problema"), "it goes once fixed");
}

#[test]
fn ctrl_plus_and_minus_zoom_the_whole_window_within_limits_and_ctrl_zero_resets_it() {
    let (mut app, _) = app();
    let plus = || keyboard::Key::Character("=".into());
    press(&mut app, plus(), None, keyboard::Modifiers::CTRL);
    press(&mut app, plus(), None, keyboard::Modifiers::CTRL);
    assert_eq!(app.scale_factor(), 1.2);
    assert_eq!(app.kept.zoom, Some(1.2), "the next start opens at the same zoom");
    assert!(app.notice.as_ref().is_some_and(|n| n.contains("120 %")), "{:?}", app.notice);
    for _ in 0..40 {
        press(&mut app, keyboard::Key::Character("-".into()), None, keyboard::Modifiers::CTRL);
    }
    assert_eq!(app.scale_factor(), 0.5, "it stops at half size");
    press(&mut app, keyboard::Key::Character("0".into()), None, keyboard::Modifiers::CTRL);
    assert_eq!((app.scale_factor(), app.kept.zoom), (1.0, None));
}
