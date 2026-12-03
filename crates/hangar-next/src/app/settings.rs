//! "Ajustes": every setting of `config.json` on one screen, opened from the palette, the
//! activity bar and Ctrl+,. Each change is checked with the rules `hangar config` uses
//! (`hangar_core::settings`), shows at once where the window can apply it, and is saved
//! through the daemon, which owns the file.

use crate::controls;
use crate::icons::Icon;
use crate::keymap::{KeyName, Stroke};
use crate::typography as ty;
use hangar_core::settings::{self as rules, Found};
use hangar_core::speech::key::{self, Service};
use iced::widget::{
    Space, button, column, container, pick_list, row, scrollable, text, text_input,
};
use iced::{Element, Length, Task};
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;

use super::overlays::hint;
use super::{App, Message, Overlay, UI_MEDIUM, UI_STRONG, background, color};

/// The screen's words, kept together for the translation that comes later.
mod words {
    pub const TITLE: &str = "Ajustes";
    pub const INTRO: &str = "Todo esto vive en config.json. También se cambia desde la \
        terminal con `hangar config` o editando el archivo; los tres caminos siguen las \
        mismas reglas.";
    pub const NO_CONFIG: &str = "Todavía no leí la config: esperá a que conecte con hangard.";
    pub const SAVED: &str = "Guardado";
    pub const SAVE: &str = "Guardar";
    pub const YES: &str = "Sí";
    pub const NO: &str = "No";
    pub const DEFAULT: &str = "por defecto";
    pub const AGENTS_INTRO: &str = "Los agentes que Hangar conoce, los que vienen incluidos y \
        los que agregaste. Una sesión nueva sin agente elegido corre el agente por defecto.";
    pub const ACCOUNTS: &str = "cuentas por";
    pub const INSTALLED: &str = "instalado";
    pub const MISSING: &str = "no está en el PATH";
    pub const BUILTIN: &str = "incluido";
    pub const CHANGED: &str = "incluido, cambiado";
    pub const ADDED: &str = "agregado";
    pub const EDIT: &str = "Editar";
    pub const REMOVE: &str = "Quitar";
    pub const RESTORE: &str = "Restaurar";
    pub const AGENT_ID: &str = "id, por ejemplo mi-agente";
    pub const AGENT_PROGRAM: &str = "comando que lo arranca";
    pub const AGENT_NAME: &str = "nombre (opcional)";
    pub const AGENT_ADD: &str = "Agregar agente";
    pub const AGENT_SAVE: &str = "Guardar agente";
    pub const CANCEL: &str = "Cancelar";
    pub const REPOS: &str = "Repositorios que Hangar conoce";
    pub const ADD_REPO: &str = "Agregar repositorio…";
    pub const HOOKS: &str = "Hooks de Claude Code";
    pub const HOOKS_WHY: &str = "Le cuentan a Hangar si cada sesión trabaja, espera o terminó.";
    pub const HOOKS_INSTALL: &str = "Instalar los hooks";
    pub const HOOKS_READING: &str = "Leyendo…";
    pub const QUIET: &str = "No molestar";
    pub const QUIET_OPEN: &str = "Elegir hasta cuándo…";
    pub const PHONE_INTRO: &str = "Seguí tus sesiones desde el teléfono.";
    pub const PHONE_CONNECT: &str = "Conectar teléfono";
    pub const OPEN_FILE: &str = "Abrir config.json";
    pub const SHOW_FOLDER: &str = "Mostrar carpeta";
    pub const RESET: &str = "Restablecer…";
    pub const RESET_ASK: &str = "Todos los ajustes vuelven a los de fábrica. Las sesiones, \
        los proyectos con sus íconos y las vistas guardadas se quedan.";
    pub const RESET_DO: &str = "Restablecer los ajustes";
    pub const CLI: &str = "Desde la terminal: hangar config list, hangar config set \
        <clave> <valor>, hangar config edit.";
    pub const HINT: &str = "Enter guarda un campo · Esc cierra";
    pub const VOICE_INTRO: &str = "Hangar lee en voz alta el final de cada turno de un agente: \
        una respuesta corta tal cual, una larga resumida. Una sesión se silencia sola desde \
        el menú de su tarjeta o con hangar voice off. \"Conversar por voz\", en ese mismo \
        menú, te escucha y le manda lo que decís; quién te escucha se elige al final.";
    pub const KEY: &str = "Clave de API";
    pub const KEY_NONE: &str = "Sin clave guardada.";
    pub const KEY_ENV: &str = "Se usa la de la variable de entorno; la de acá no hace falta.";
    pub const KEY_SAVED: &str = "Guardada, termina en";
    pub const KEY_WHERE: &str = "Se guarda en un archivo que solo tu usuario puede leer, nunca \
        en config.json. Dejalo vacío y Guardar la borra.";
    pub const PROBLEM: &str = "config.json tiene un problema";
}

/// The screen's parts, in the order the side list shows them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Section {
    #[default]
    Appearance,
    Agents,
    Workspaces,
    Behavior,
    Phone,
    Voice,
    Advanced,
}

impl Section {
    pub const ALL: [Section; 7] = [
        Section::Appearance,
        Section::Agents,
        Section::Workspaces,
        Section::Behavior,
        Section::Phone,
        Section::Voice,
        Section::Advanced,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Section::Appearance => "Apariencia",
            Section::Agents => "Agentes",
            Section::Workspaces => "Espacios de trabajo",
            Section::Behavior => "Comportamiento",
            Section::Phone => "Teléfono",
            Section::Voice => "Voz",
            Section::Advanced => "Avanzado",
        }
    }
}

/// What the screen holds while it is open.
#[derive(Clone, Debug, Default)]
pub struct Screen {
    pub section: Section,
    /// Text typed in a field and not saved yet, by setting name.
    drafts: HashMap<&'static str, String>,
    /// Why a value was refused, by setting name or `agent`.
    errors: HashMap<&'static str, String>,
    /// The last thing saved, said under the title.
    saved: Option<String>,
    agent: AgentForm,
    /// The state hooks in Claude Code's settings: how many of how many, and the file.
    hooks: Option<Result<(usize, usize, PathBuf), String>>,
    hooks_busy: bool,
    confirm_reset: bool,
    /// Where each speech service's key is, read when the voice section opens.
    keys: Vec<(Service, key::Found)>,
}

#[derive(Clone, Debug, Default)]
struct AgentForm {
    id: String,
    program: String,
    name: String,
    /// The form changes an agent already listed instead of adding one.
    editing: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentField {
    Id,
    Program,
    Name,
}

#[derive(Clone, Debug)]
pub enum Msg {
    Section(Section),
    /// A field's text changed.
    Draft(&'static str, String),
    /// Enter or "Guardar" on a field.
    Commit(&'static str),
    /// A choice from a list or a yes/no.
    Pick(&'static str, String),
    AgentField(AgentField, String),
    AgentSave,
    AgentEdit(String),
    AgentRemove(String),
    AgentCancel,
    Hooks(Result<(usize, usize, PathBuf), String>),
    HooksInstall,
    HooksDone(Result<String, String>),
    OpenFile,
    ShowFolder,
    /// "Restablecer…" asks (`true`) or the question is cancelled.
    Reset(bool),
    ResetConfirm,
    Close,
}

/// The id of a setting's text field, for tests and focus.
pub fn field_id(key: &str) -> String {
    format!("setting-{key}")
}

fn key(name: &str) -> Found {
    rules::find(name).unwrap_or(Found::TicketLink(String::new()))
}

fn label_of(name: &str) -> &'static str {
    rules::KEYS.iter().find(|k| k.name == name).map_or("", |k| k.label)
}

/// What a choice is called on screen.
fn choice_label(value: &str) -> &'static str {
    match value {
        "dark" => "Oscuro",
        "light" => "Claro",
        "chat" => "Conversación",
        "terminal" => "Terminal",
        "cómoda" => "Cómoda",
        "compacta" => "Compacta",
        "system" => "Del sistema",
        "gemini" => "Gemini",
        "vertex" => "Vertex AI",
        "elevenlabs" => "ElevenLabs",
        "command" => "Un comando",
        "none" => "Ninguno, las primeras frases",
        _ => "",
    }
}

/// The draft name of a service's key field.
fn key_field(service: Service) -> &'static str {
    match service {
        Service::Gemini => "key.gemini",
        Service::ElevenLabs => "key.elevenlabs",
    }
}

fn choice_value(choices: &[&'static str], label: &str) -> Option<&'static str> {
    choices.iter().copied().find(|c| choice_label(c) == label)
}

impl App {
    pub(super) fn open_settings(&mut self, section: Option<Section>) -> Task<Message> {
        let mut screen = Screen::default();
        if let Some(section) = section {
            screen.section = section;
        }
        screen.keys = self.read_keys();
        self.overlay = Overlay::Settings(Box::new(screen));
        read_hooks()
    }

    fn screen(&mut self) -> Option<&mut Screen> {
        match &mut self.overlay {
            Overlay::Settings(screen) => Some(screen),
            _ => None,
        }
    }

    pub(super) fn settings_key(&mut self, stroke: Stroke) -> Task<Message> {
        if stroke.key == KeyName::Escape {
            self.overlay = Overlay::None;
        }
        Task::none()
    }

    pub(super) fn settings_update(&mut self, msg: Msg) -> Task<Message> {
        match msg {
            Msg::Section(section) => {
                if let Some(screen) = self.screen() {
                    screen.section = section;
                    screen.confirm_reset = false;
                }
            }
            Msg::Draft(name, value) => {
                if let Some(screen) = self.screen() {
                    screen.drafts.insert(name, value);
                    screen.errors.remove(name);
                }
            }
            Msg::Commit(name) if name.starts_with("key.") => {
                let service = Service::ALL.into_iter().find(|s| name == key_field(*s));
                let typed = self.screen().and_then(|s| s.drafts.remove(name)).unwrap_or_default();
                let Some(service) = service else { return Task::none() };
                let file = service.file_in(&self.config_dir());
                let stored = key::store(&file, &typed).map_err(|e| format!("{e:#}"));
                let keys = self.read_keys();
                if let Some(screen) = self.screen() {
                    screen.keys = keys;
                    match stored {
                        Ok(()) => screen.saved = Some(format!("{}: {}", words::SAVED, words::KEY)),
                        Err(e) => {
                            screen.errors.insert(name, e);
                        }
                    }
                }
            }
            Msg::Commit(name) => {
                let typed = self.screen().and_then(|s| s.drafts.get(name).cloned());
                if let Some(typed) = typed {
                    self.change_setting(name, |doc| rules::set(doc, &key(name), &typed));
                }
            }
            Msg::Pick(name, value) => {
                self.change_setting(name, |doc| rules::set(doc, &key(name), &value));
            }
            Msg::AgentField(field, value) => {
                if let Some(screen) = self.screen() {
                    let form = &mut screen.agent;
                    match field {
                        AgentField::Id => form.id = value,
                        AgentField::Program => form.program = value,
                        AgentField::Name => form.name = value,
                    }
                    screen.errors.remove("agent");
                }
            }
            Msg::AgentSave => {
                let form = self.screen().map(|s| s.agent.clone()).unwrap_or_default();
                let name = Some(form.name.as_str()).filter(|n| !n.trim().is_empty());
                let saved = self.change_setting("agent", |doc| {
                    rules::add_agent(doc, &form.id, &form.program, name)
                });
                if saved && let Some(screen) = self.screen() {
                    screen.agent = AgentForm::default();
                }
            }
            Msg::AgentEdit(id) => {
                let found = self.config.as_ref().map(|c| {
                    let registry = c.registry();
                    let profile = registry.get(&id).cloned();
                    let patch = c.agents.iter().find(|a| a.id == id).cloned();
                    (profile, patch)
                });
                if let (Some((Some(profile), patch)), Some(screen)) = (found, self.screen()) {
                    screen.agent = AgentForm {
                        id: profile.id.clone(),
                        program: profile.program.clone(),
                        name: patch.and_then(|p| p.name).unwrap_or(profile.name),
                        editing: true,
                    };
                }
            }
            Msg::AgentRemove(id) => {
                self.change_setting("agent", |doc| rules::remove_agent(doc, &id).map(|_| ()));
            }
            Msg::AgentCancel => {
                if let Some(screen) = self.screen() {
                    screen.agent = AgentForm::default();
                }
            }
            Msg::Hooks(found) => {
                if let Some(screen) = self.screen() {
                    screen.hooks = Some(found);
                    screen.hooks_busy = false;
                }
            }
            Msg::HooksInstall => {
                if let Some(screen) = self.screen() {
                    screen.hooks_busy = true;
                }
                return background(|| {
                    let path = hangar_cli::hooks::default_settings_path();
                    Message::Settings(Msg::HooksDone(hangar_cli::hooks::install_at(&path)))
                });
            }
            Msg::HooksDone(result) => {
                if let Some(screen) = self.screen() {
                    screen.hooks_busy = false;
                    match result {
                        Ok(said) => screen.saved = Some(said),
                        Err(e) => {
                            screen.errors.insert("hooks", e);
                        }
                    }
                }
                return read_hooks();
            }
            Msg::OpenFile => {
                let path = self.config_file();
                return self.update(Message::OpenUrl(path.to_string_lossy().into_owned()));
            }
            Msg::ShowFolder => {
                let path = self.config_file();
                let folder = path.parent().map(PathBuf::from).unwrap_or(path);
                return self.update(Message::OpenUrl(folder.to_string_lossy().into_owned()));
            }
            Msg::Reset(ask) => {
                if let Some(screen) = self.screen() {
                    screen.confirm_reset = ask;
                }
            }
            Msg::ResetConfirm => {
                let reset = self.change_setting("reset", |doc| {
                    *doc = rules::reset(doc)?;
                    Ok(())
                });
                if reset && let Some(screen) = self.screen() {
                    screen.confirm_reset = false;
                    screen.drafts.clear();
                }
            }
            Msg::Close => self.overlay = Overlay::None,
        }
        Task::none()
    }

    /// Shows what `self.config` holds wherever the window can without a restart: the
    /// sidebar's settings, the chat's, the terminal font and the theme.
    pub(super) fn apply_config(&mut self) {
        let Some(config) = &self.config else { return };
        let filters = self.local.settings.filters.clone();
        self.local.settings = super::local::Settings::from_config(config);
        self.local.settings.filters = filters;
        let (font, theme) = (config.font.clone(), config.theme.clone());
        self.apply_font(&font);
        self.apply_theme(&theme);
    }

    /// The terminal font from its description, when it is not the one in use.
    pub(super) fn apply_font(&mut self, font: &str) {
        if self.font_applied.as_deref() == Some(font) {
            return;
        }
        self.font_applied = Some(font.to_string());
        super::apply_family(super::font_family(font));
        // Zooming by nothing still measures the cells again in the new family.
        let size = crate::terminal_view::font_size(font);
        self.zoom(size.map_or(0.0, |size| size - self.metrics.font_size));
    }

    /// The window's colours: `light`, or the dark default for anything else.
    pub(super) fn apply_theme(&mut self, name: &str) {
        let name = if name.trim().is_empty() {
            self.tokens.default_theme.clone()
        } else {
            name.trim().to_string()
        };
        if self.theme_applied == name {
            return;
        }
        self.palette = self.tokens.theme(&name).clone();
        self.theme_applied = name;
        for attached in self.attached.values() {
            attached.cache.clear();
            attached.preview_cache.clear();
        }
        self.logo_caches.values().for_each(iced::widget::canvas::Cache::clear);
    }

    /// The folder of this window's `config.json`, where the key files live too.
    fn config_dir(&self) -> PathBuf {
        hangar_core::config::roots(self.profile.as_deref()).config
    }

    fn read_keys(&self) -> Vec<(Service, key::Found)> {
        let dir = self.config_dir();
        Service::ALL.into_iter().map(|s| (s, s.found_in(&dir))).collect()
    }

    /// "Voz": the switch, the voice and its provider's settings, the key, and the summary.
    fn voice<'a>(
        &'a self,
        screen: &'a Screen,
        config: &'a hangar_core::config::Config,
        doc: &Value,
    ) -> Element<'a, Message> {
        let p = &self.palette;
        let speech = &config.speech;
        let mut items = vec![
            text(words::VOICE_INTRO).size(ty::SMALL).color(color(p.text.secondary)).into(),
            self.yes_no(screen, "speech.enabled", doc),
            self.choices(screen, "speech.provider", doc, hangar_core::speech::PROVIDERS),
        ];
        let provider = speech.provider();
        if provider != "command" {
            items.push(self.field(screen, "speech.voice", doc));
        }
        match provider {
            "gemini" | "vertex" | "elevenlabs" => {
                items.push(self.field(screen, "speech.model", doc))
            }
            "command" => items.push(self.field(screen, "speech.command", doc)),
            _ => {}
        }
        let summarizer = speech.summarizer();
        let listener = speech.listener();
        let uses = |name: &str| [provider, summarizer, listener].contains(&name);
        if uses("vertex") {
            items.push(self.field(screen, "speech.vertex_project", doc));
            items.push(self.field(screen, "speech.vertex_location", doc));
        }
        if uses("gemini") {
            items.push(self.key_field(screen, Service::Gemini));
        }
        if uses("elevenlabs") {
            items.push(self.key_field(screen, Service::ElevenLabs));
        }
        items.push(self.field(screen, "speech.language", doc));
        items.push(self.choices(
            screen,
            "speech.summarizer",
            doc,
            hangar_core::speech::SUMMARIZERS,
        ));
        match summarizer {
            "gemini" | "vertex" => items.push(self.field(screen, "speech.summarizer_model", doc)),
            "command" => items.push(self.field(screen, "speech.summarizer_command", doc)),
            _ => {}
        }
        items.push(self.choices(screen, "speech.listen", doc, hangar_core::speech::LISTENERS));
        match listener {
            "gemini" | "vertex" | "elevenlabs" => {
                items.push(self.field(screen, "speech.listen_model", doc))
            }
            "command" => items.push(self.field(screen, "speech.listen_command", doc)),
            _ => {}
        }
        self.section(items)
    }

    /// A service's API key: a hidden field that saves to its private file, and where the key
    /// in use comes from, never the key itself.
    fn key_field<'a>(&'a self, screen: &'a Screen, service: Service) -> Element<'a, Message> {
        let p = &self.palette;
        let name = key_field(service);
        let typed = screen.drafts.get(name).cloned().unwrap_or_default();
        let input = text_input("", &typed)
            .id(iced::widget::Id::from(field_id(name)))
            .secure(true)
            .on_input(move |typed| Message::Settings(Msg::Draft(name, typed)))
            .on_submit(Message::Settings(Msg::Commit(name)))
            .size(ty::BODY)
            .padding([6, 10])
            .style(move |_, status| controls::input(p, status));
        let save = controls::labelled(
            text(words::SAVE).size(ty::SMALL),
            controls::Kind::Secondary,
            controls::SMALL,
            Some(Message::Settings(Msg::Commit(name))),
            p,
        );
        let found = screen.keys.iter().find(|(s, _)| *s == service).map(|(_, f)| f.clone());
        let status = match found.unwrap_or(key::Found::None) {
            key::Found::None => words::KEY_NONE.to_string(),
            key::Found::Env => format!("{} ({})", words::KEY_ENV, service.env()),
            key::Found::File(hint) => format!("{} {hint}.", words::KEY_SAVED),
        };
        let label = match service {
            Service::Gemini => format!("{} de Gemini", words::KEY),
            Service::ElevenLabs => format!("{} de ElevenLabs", words::KEY),
        };
        let mut item = column![
            text(label).font(UI_MEDIUM).size(ty::BODY),
            row![input, save].spacing(8).align_y(iced::Alignment::Center),
            text(status).size(ty::SMALL).color(color(p.text.secondary)),
            text(words::KEY_WHERE).size(ty::MICRO).color(color(p.text.tertiary)),
        ]
        .spacing(6);
        if let Some(error) = screen.errors.get(name) {
            item = item.push(text(error.clone()).size(ty::SMALL).color(color(p.status.danger)));
        }
        item.into()
    }

    /// The `config.json` this window reads.
    fn config_file(&self) -> PathBuf {
        hangar_core::config::roots(self.profile.as_deref()).config.join("config.json")
    }

    /// Checks and applies `change` to the config, saves it through the daemon and shows it.
    /// `false`, with the reason under the field `name`, when it was refused.
    fn change_setting(
        &mut self,
        name: &'static str,
        change: impl FnOnce(&mut Value) -> Result<(), String>,
    ) -> bool {
        let Some(mut copy) = self.config.clone() else {
            if let Some(screen) = self.screen() {
                screen.errors.insert(name, words::NO_CONFIG.into());
            }
            return false;
        };
        if let Err(e) = rules::edit(&mut copy, change) {
            if let Some(screen) = self.screen() {
                screen.errors.insert(name, e);
            }
            return false;
        }
        self.save(|config| *config = copy);
        self.apply_config();
        let applies = rules::KEYS.iter().find(|k| k.name == name).map(|k| k.applies.label());
        if let Some(screen) = self.screen() {
            screen.drafts.remove(name);
            screen.errors.remove(name);
            screen.saved = Some(match (label_of(name), applies) {
                ("", _) | (_, None) => words::SAVED.to_string(),
                (label, Some(applies)) => format!("{}: {label}, se ve {applies}", words::SAVED),
            });
        }
        true
    }

    pub(super) fn settings_view(&self) -> Element<'_, Message> {
        let p = &self.palette;
        let Overlay::Settings(screen) = &self.overlay else { return Space::new().into() };
        let mut nav = column![].spacing(2).width(180);
        for section in Section::ALL {
            let on = screen.section == section;
            nav = nav.push(
                button(text(section.label()).size(ty::BODY))
                    .width(Length::Fill)
                    .padding([6, 10])
                    .on_press(Message::Settings(Msg::Section(section)))
                    .style(move |_, status| controls::menu_row(p, true, on, status)),
            );
        }
        let mut body = column![
            row![
                text(words::TITLE).font(UI_STRONG).size(ty::HEADING),
                Space::new().width(Length::Fill),
                controls::icon_button(
                    Icon::Close,
                    Some(Message::Settings(Msg::Close)),
                    false,
                    controls::SMALL,
                    p
                ),
            ]
            .align_y(iced::Alignment::Center),
            text(words::INTRO).size(ty::SMALL).color(color(p.text.tertiary)),
        ]
        .spacing(12)
        .padding(24)
        .max_width(760);
        if let Some(problem) = self.config_problem.as_ref().or(self.local.config_problem.as_ref()) {
            body = body.push(
                container(
                    column![
                        text(words::PROBLEM).font(UI_MEDIUM).size(ty::BODY),
                        text(problem.clone()).size(ty::SMALL),
                    ]
                    .spacing(4),
                )
                .padding(10)
                .width(Length::Fill)
                .style(move |_| container::Style {
                    text_color: Some(color(p.status.danger)),
                    border: iced::Border {
                        color: color(p.status.danger),
                        width: 1.0,
                        radius: controls::RADIUS.into(),
                    },
                    ..container::Style::default()
                }),
            );
        }
        if let Some(saved) = &screen.saved {
            body = body.push(text(saved.clone()).size(ty::SMALL).color(color(p.state.done)));
        }
        let content = match self.config.as_ref() {
            None => text(words::NO_CONFIG).size(ty::BODY).color(color(p.text.secondary)).into(),
            Some(config) => {
                let doc = serde_json::to_value(config).unwrap_or(Value::Null);
                match screen.section {
                    Section::Appearance => self.appearance(screen, &doc),
                    Section::Agents => self.agents(screen, config, &doc),
                    Section::Workspaces => self.workspaces(screen, config, &doc),
                    Section::Behavior => self.behavior(screen, &doc),
                    Section::Phone => self.phone(),
                    Section::Voice => self.voice(screen, config, &doc),
                    Section::Advanced => self.advanced(screen),
                }
            }
        };
        body = body.push(content).push(hint(words::HINT, p));
        let side = container(nav).padding([24, 12]).height(Length::Fill).style(move |_| {
            container::Style {
                background: super::shell::fill(color(p.bg.panel)),
                ..container::Style::default()
            }
        });
        row![side, scrollable(body).width(Length::Fill).height(Length::Fill)]
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    /// A setting's row: its label, what it takes and when it is seen, then `control`, then
    /// why the last value was refused.
    fn setting<'a>(
        &'a self,
        screen: &'a Screen,
        name: &'static str,
        doc: &Value,
        control: Element<'a, Message>,
    ) -> Element<'a, Message> {
        let p = &self.palette;
        let found = key(name);
        let set = rules::is_set(doc, &found);
        let applies = match &found {
            Found::Key(k) => k.applies.label(),
            Found::TicketLink(_) => "",
        };
        let default = match &found {
            Found::Key(k) => rules::show(&rules::default_value(k)),
            Found::TicketLink(_) => String::new(),
        };
        let note = match set {
            true => format!("{name} · se ve {applies} · {}: {default}", words::DEFAULT),
            false => format!("{name} · se ve {applies} · {}", words::DEFAULT),
        };
        let mut item = column![
            text(label_of(name)).font(UI_MEDIUM).size(ty::BODY),
            control,
            text(note).size(ty::MICRO).color(color(p.text.tertiary)),
        ]
        .spacing(6);
        if let Some(error) = screen.errors.get(name) {
            item = item.push(text(error.clone()).size(ty::SMALL).color(color(p.status.danger)));
        }
        item.into()
    }

    /// A text field that saves on Enter or "Guardar".
    fn field<'a>(
        &'a self,
        screen: &'a Screen,
        name: &'static str,
        doc: &Value,
    ) -> Element<'a, Message> {
        let p = &self.palette;
        let value = screen
            .drafts
            .get(name)
            .cloned()
            .unwrap_or_else(|| rules::show(&rules::get(doc, &key(name))));
        let input = text_input("", &value)
            .id(iced::widget::Id::from(field_id(name)))
            .on_input(move |typed| Message::Settings(Msg::Draft(name, typed)))
            .on_submit(Message::Settings(Msg::Commit(name)))
            .size(ty::BODY)
            .padding([6, 10])
            .style(move |_, status| controls::input(p, status));
        let dirty = screen.drafts.contains_key(name);
        let save = controls::labelled(
            text(words::SAVE).size(ty::SMALL),
            controls::Kind::Secondary,
            controls::SMALL,
            dirty.then_some(Message::Settings(Msg::Commit(name))),
            p,
        );
        let control = row![input, save].spacing(8).align_y(iced::Alignment::Center);
        self.setting(screen, name, doc, control.into())
    }

    /// A list of choices that saves on picking one.
    fn choices<'a>(
        &'a self,
        screen: &'a Screen,
        name: &'static str,
        doc: &Value,
        choices: &'static [&'static str],
    ) -> Element<'a, Message> {
        let p = &self.palette;
        let current = rules::show(&rules::get(doc, &key(name)));
        let labels: Vec<&'static str> = choices.iter().map(|c| choice_label(c)).collect();
        let picked = choices.iter().find(|c| **c == current).map(|c| choice_label(c));
        let list = pick_list(labels, picked, move |label: &'static str| {
            let value = choice_value(choices, label).unwrap_or_default();
            Message::Settings(Msg::Pick(name, value.to_string()))
        })
        .text_size(ty::BODY)
        .padding([6, 10])
        .style(move |_, status| controls::picker(p, status))
        .menu_style(move |_| controls::picker_menu(p));
        self.setting(screen, name, doc, list.into())
    }

    /// Two buttons, "Sí" and "No", the current one lit.
    fn yes_no<'a>(
        &'a self,
        screen: &'a Screen,
        name: &'static str,
        doc: &Value,
    ) -> Element<'a, Message> {
        let p = &self.palette;
        let on = rules::get(doc, &key(name)).as_bool().unwrap_or(false);
        let option = |label: &'static str, value: bool| {
            button(text(label).size(ty::SMALL))
                .padding([4, 12])
                .on_press(Message::Settings(Msg::Pick(name, value.to_string())))
                .style(move |_, status| controls::chip(p, on == value, status))
        };
        let control = row![option(words::YES, true), option(words::NO, false)].spacing(4);
        self.setting(screen, name, doc, control.into())
    }

    fn section<'a>(&self, items: Vec<Element<'a, Message>>) -> Element<'a, Message> {
        column(items).spacing(18).into()
    }

    fn appearance<'a>(&'a self, screen: &'a Screen, doc: &Value) -> Element<'a, Message> {
        self.section(vec![
            self.choices(screen, "appearance.theme", doc, rules::THEMES),
            self.field(screen, "appearance.font", doc),
            self.field(screen, "appearance.font_size", doc),
        ])
    }

    fn agents<'a>(
        &'a self,
        screen: &'a Screen,
        config: &'a hangar_core::config::Config,
        doc: &Value,
    ) -> Element<'a, Message> {
        let p = &self.palette;
        let registry = config.registry();
        let ids: Vec<String> = registry
            .all()
            .iter()
            .map(|a| a.id.clone())
            .filter(|id| id != hangar_core::pane::SHELL)
            .collect();
        let current = config.default_run().unwrap_or_else(|| "claude".into());
        let default = pick_list(ids, Some(current), |id: String| {
            Message::Settings(Msg::Pick("agents.default", id))
        })
        .text_size(ty::BODY)
        .padding([6, 10])
        .style(move |_, status| controls::picker(p, status))
        .menu_style(move |_| controls::picker_menu(p));
        let mut items = vec![
            text(words::AGENTS_INTRO).size(ty::SMALL).color(color(p.text.secondary)).into(),
            self.setting(screen, "agents.default", doc, default.into()),
            self.field(screen, "agents.command", doc),
        ];
        let builtin = hangar_core::agent::Registry::builtin();
        let mut list = column![].spacing(4);
        for profile in registry.all() {
            let is_builtin = builtin.get(&profile.id).is_some();
            let patched = config.agents.iter().any(|a| a.id == profile.id);
            let origin = match (is_builtin, patched) {
                (true, false) => words::BUILTIN,
                (true, true) => words::CHANGED,
                (false, _) => words::ADDED,
            };
            let program = match profile.id.as_str() {
                "claude" => config.command.clone(),
                _ => profile.program.clone(),
            };
            let found = match hangar_core::agent::installed(&program) {
                true => words::INSTALLED,
                false => words::MISSING,
            };
            let accounts = profile
                .account
                .as_ref()
                .map(|a| format!(" · {} {} ({})", words::ACCOUNTS, a.env, a.default_dir))
                .unwrap_or_default();
            let about = format!("{program} · {origin} · {found}{accounts}");
            let mut line = row![
                text(format!("{} {}", profile.glyph, profile.name)).font(UI_MEDIUM).size(ty::BODY),
                text(about).size(ty::SMALL).color(color(p.text.secondary)),
                Space::new().width(Length::Fill),
                controls::labelled(
                    text(words::EDIT).size(ty::SMALL),
                    controls::Kind::Ghost,
                    controls::SMALL,
                    Some(Message::Settings(Msg::AgentEdit(profile.id.clone()))),
                    p,
                ),
            ]
            .spacing(10)
            .align_y(iced::Alignment::Center);
            if patched {
                let label = if is_builtin { words::RESTORE } else { words::REMOVE };
                line = line.push(controls::labelled(
                    text(label).size(ty::SMALL),
                    controls::Kind::DangerSoft,
                    controls::SMALL,
                    Some(Message::Settings(Msg::AgentRemove(profile.id.clone()))),
                    p,
                ));
            }
            list = list.push(line);
        }
        items.push(list.into());
        items.push(self.agent_form(screen));
        self.section(items)
    }

    fn agent_form<'a>(&'a self, screen: &'a Screen) -> Element<'a, Message> {
        let p = &self.palette;
        let form = &screen.agent;
        let input =
            |placeholder: &'static str, value: &str, field: AgentField, id: &'static str| {
                text_input(placeholder, value)
                    .id(iced::widget::Id::new(id))
                    .on_input(move |typed| Message::Settings(Msg::AgentField(field, typed)))
                    .on_submit(Message::Settings(Msg::AgentSave))
                    .size(ty::BODY)
                    .padding([6, 10])
                    .style(move |_, status| controls::input(p, status))
            };
        let save = if form.editing { words::AGENT_SAVE } else { words::AGENT_ADD };
        let mut buttons = row![controls::labelled(
            text(save).size(ty::SMALL),
            controls::Kind::Primary,
            controls::SMALL,
            Some(Message::Settings(Msg::AgentSave)),
            p,
        )]
        .spacing(8);
        if form.editing || !form.id.is_empty() || !form.program.is_empty() {
            buttons = buttons.push(controls::labelled(
                text(words::CANCEL).size(ty::SMALL),
                controls::Kind::Ghost,
                controls::SMALL,
                Some(Message::Settings(Msg::AgentCancel)),
                p,
            ));
        }
        let mut form_view = column![
            row![
                input(words::AGENT_ID, &form.id, AgentField::Id, "agent-id").width(180),
                input(words::AGENT_PROGRAM, &form.program, AgentField::Program, "agent-program"),
                input(words::AGENT_NAME, &form.name, AgentField::Name, "agent-name").width(160),
            ]
            .spacing(8),
            buttons,
        ]
        .spacing(8);
        if let Some(error) = screen.errors.get("agent") {
            form_view =
                form_view.push(text(error.clone()).size(ty::SMALL).color(color(p.status.danger)));
        }
        form_view.into()
    }

    fn workspaces<'a>(
        &'a self,
        screen: &'a Screen,
        config: &'a hangar_core::config::Config,
        doc: &Value,
    ) -> Element<'a, Message> {
        let p = &self.palette;
        let mut repos = column![text(words::REPOS).font(UI_MEDIUM).size(ty::BODY)].spacing(4);
        for repo in &config.repos {
            repos = repos.push(
                row![
                    text(repo.display().to_string()).size(ty::SMALL),
                    Space::new().width(Length::Fill),
                    controls::labelled(
                        text(words::REMOVE).size(ty::SMALL),
                        controls::Kind::DangerSoft,
                        controls::SMALL,
                        Some(Message::RemoveProject(repo.clone())),
                        p,
                    ),
                ]
                .align_y(iced::Alignment::Center),
            );
        }
        repos = repos.push(controls::labelled(
            text(words::ADD_REPO).size(ty::SMALL),
            controls::Kind::Secondary,
            controls::SMALL,
            Some(Message::PickRepo(false)),
            p,
        ));
        self.section(vec![
            self.field(screen, "workspaces.dir", doc),
            self.field(screen, "workspaces.chats_dir", doc),
            repos.into(),
        ])
    }

    fn behavior<'a>(&'a self, screen: &'a Screen, doc: &Value) -> Element<'a, Message> {
        let p = &self.palette;
        let hooks: Element<'a, Message> = {
            let status = match (&screen.hooks, screen.hooks_busy) {
                (_, true) | (None, _) => words::HOOKS_READING.to_string(),
                (Some(Ok((present, total, path))), _) => {
                    format!("{present} de {total} instalados en {}", path.display())
                }
                (Some(Err(e)), _) => e.clone(),
            };
            let complete =
                matches!(&screen.hooks, Some(Ok((present, total, _))) if present == total);
            let mut line = column![
                text(words::HOOKS).font(UI_MEDIUM).size(ty::BODY),
                text(words::HOOKS_WHY).size(ty::SMALL).color(color(p.text.secondary)),
                text(status).size(ty::SMALL).color(color(p.text.tertiary)),
            ]
            .spacing(4);
            if !complete {
                line = line.push(controls::labelled(
                    text(words::HOOKS_INSTALL).size(ty::SMALL),
                    controls::Kind::Secondary,
                    controls::SMALL,
                    (!screen.hooks_busy).then_some(Message::Settings(Msg::HooksInstall)),
                    p,
                ));
            }
            if let Some(error) = screen.errors.get("hooks") {
                line = line.push(text(error.clone()).size(ty::SMALL).color(color(p.status.danger)));
            }
            line.into()
        };
        let quiet = column![
            text(words::QUIET).font(UI_MEDIUM).size(ty::BODY),
            controls::labelled(
                text(words::QUIET_OPEN).size(ty::SMALL),
                controls::Kind::Secondary,
                controls::SMALL,
                Some(Message::QuietPicker(true)),
                p,
            ),
        ]
        .spacing(6);
        self.section(vec![
            self.choices(screen, "behavior.default_view", doc, rules::VIEWS),
            self.choices(screen, "behavior.chat_density", doc, rules::DENSITIES),
            self.yes_no(screen, "behavior.hide_rails", doc),
            self.yes_no(screen, "behavior.browser_view", doc),
            self.yes_no(screen, "terminal.allow_clipboard_write", doc),
            quiet.into(),
            hooks,
        ])
    }

    fn phone(&self) -> Element<'_, Message> {
        let p = &self.palette;
        column![
            text(words::PHONE_INTRO).size(ty::BODY).color(color(p.text.secondary)),
            controls::labelled(
                text(words::PHONE_CONNECT).size(ty::SMALL),
                controls::Kind::Primary,
                controls::DEFAULT,
                Some(Message::ConnectPhone),
                p,
            ),
        ]
        .spacing(12)
        .into()
    }

    fn advanced<'a>(&'a self, screen: &'a Screen) -> Element<'a, Message> {
        let p = &self.palette;
        let file = self.config_file();
        let action = |label: &'static str, kind, message| {
            controls::labelled(text(label).size(ty::SMALL), kind, controls::SMALL, Some(message), p)
        };
        let mut reset = column![action(
            words::RESET,
            controls::Kind::DangerSoft,
            Message::Settings(Msg::Reset(true))
        )]
        .spacing(8);
        if screen.confirm_reset {
            reset = reset.push(text(words::RESET_ASK).size(ty::SMALL).color(color(p.state.needs)));
            reset = reset.push(
                row![
                    action(
                        words::RESET_DO,
                        controls::Kind::Danger,
                        Message::Settings(Msg::ResetConfirm)
                    ),
                    action(
                        words::CANCEL,
                        controls::Kind::Ghost,
                        Message::Settings(Msg::Reset(false))
                    ),
                ]
                .spacing(8),
            );
        }
        if let Some(error) = screen.errors.get("reset") {
            reset = reset.push(text(error.clone()).size(ty::SMALL).color(color(p.status.danger)));
        }
        column![
            text(file.display().to_string()).size(ty::SMALL).color(color(p.text.secondary)),
            row![
                action(
                    words::OPEN_FILE,
                    controls::Kind::Secondary,
                    Message::Settings(Msg::OpenFile)
                ),
                action(
                    words::SHOW_FOLDER,
                    controls::Kind::Secondary,
                    Message::Settings(Msg::ShowFolder)
                ),
            ]
            .spacing(8),
            text(words::CLI).size(ty::SMALL).color(color(p.text.tertiary)),
            reset,
        ]
        .spacing(14)
        .into()
    }
}

/// Reads the Claude Code hooks off the window's thread.
fn read_hooks() -> Task<Message> {
    background(|| Message::Settings(Msg::Hooks(hangar_cli::hooks::installed_default())))
}
