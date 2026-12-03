//! Every setting of `config.json` by a dotted name (`appearance.theme`), with its default,
//! its rules and when it takes effect. `hangar config`, the window's settings screen and the
//! daemon's watch on the file all read and check settings here, so the three agree.
//!
//! Settings are read and written on the file's JSON, not on [`Config`], so a change touches
//! only its own key: unknown keys, and the user's own values of every other key, stay as they
//! were. The labels are the window's Spanish text, kept in this one table.

use crate::config::Config;
use serde_json::{Map, Value};
use std::fmt;
use std::path::{Path, PathBuf};

/// What a setting holds, which decides how a typed value is read and checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// One line of text that cannot be empty.
    Text,
    /// An absolute folder or file; `~` stands for the home folder.
    Path,
    /// The same, or empty for "the default place".
    OptionalPath,
    /// One line of text, or empty for the default.
    OptionalText,
    Flag,
    /// One of these words.
    Choice(&'static [&'static str]),
    /// The family half of `font`.
    FontFamily,
    /// The size half of `font`, in points.
    FontSize,
    /// An agent id of the registry.
    Agent,
    /// A list of folders, changed with `hangar add-project` and `remove-project`.
    Folders,
    /// A tracker address with `{key}` in it.
    Url,
}

/// When a change is seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Applies {
    /// At once, in every window.
    Now,
    /// For sessions, worktrees or chats opened after the change.
    NewSessions,
    /// The next time Hangar starts.
    Restart,
}

impl Applies {
    pub fn label(self) -> &'static str {
        match self {
            Applies::Now => "al instante",
            Applies::NewSessions => "en las sesiones nuevas",
            Applies::Restart => "al reiniciar Hangar",
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            Applies::Now => "now",
            Applies::NewSessions => "new-sessions",
            Applies::Restart => "restart",
        }
    }
}

/// One setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    /// The dotted name `hangar config` takes.
    pub name: &'static str,
    /// Where it is in `config.json`.
    pub path: &'static [&'static str],
    pub kind: Kind,
    pub applies: Applies,
    /// What the window calls it.
    pub label: &'static str,
}

pub const THEMES: &[&str] = &["dark", "light"];
pub const VIEWS: &[&str] = &["chat", "terminal"];
pub const DENSITIES: &[&str] = &["cómoda", "compacta"];

/// The smallest and largest terminal font sizes, in points.
pub const FONT_SIZES: (f32, f32) = (6.0, 72.0);

const DEFAULT_FAMILY: &str = "JetBrains Mono";
const DEFAULT_SIZE: &str = "11";

/// Every setting, in the order `hangar config list` prints them.
pub const KEYS: &[Key] = &[
    key("appearance.theme", &["theme"], Kind::Choice(THEMES), Applies::Now, "Tema"),
    key("appearance.font", &["font"], Kind::FontFamily, Applies::Now, "Fuente de la terminal"),
    key("appearance.font_size", &["font"], Kind::FontSize, Applies::Now, "Tamaño de la fuente"),
    key("agents.command", &["command"], Kind::Text, Applies::NewSessions, "Comando de Claude Code"),
    key(
        "agents.default",
        &["default_agent"],
        Kind::Agent,
        Applies::NewSessions,
        "Agente por defecto",
    ),
    key(
        "workspaces.dir",
        &["workspaces_dir"],
        Kind::Path,
        Applies::NewSessions,
        "Carpeta de los worktrees nuevos",
    ),
    key(
        "workspaces.chats_dir",
        &["chats_dir"],
        Kind::Path,
        Applies::NewSessions,
        "Carpeta de los chats libres",
    ),
    key("workspaces.repos", &["repos"], Kind::Folders, Applies::Now, "Repositorios"),
    key(
        "behavior.default_view",
        &["chat", "default_view"],
        Kind::Choice(VIEWS),
        Applies::Now,
        "Una sesión abre en",
    ),
    key(
        "behavior.chat_density",
        &["chat", "density"],
        Kind::Choice(DENSITIES),
        Applies::Now,
        "Densidad del chat",
    ),
    key(
        "behavior.hide_rails",
        &["chat", "hide_rails"],
        Kind::Flag,
        Applies::Now,
        "Ocultar los rieles del chat",
    ),
    key(
        "behavior.browser_view",
        &["browser_view"],
        Kind::Flag,
        Applies::NewSessions,
        "Ver el navegador de los agentes",
    ),
    key(
        "terminal.allow_clipboard_write",
        &["terminal", "allow_clipboard_write"],
        Kind::Flag,
        Applies::Restart,
        "Los programas pueden escribir el portapapeles",
    ),
    key(
        "voice.binary",
        &["voice", "binary"],
        Kind::OptionalPath,
        Applies::Restart,
        "Programa de dictado",
    ),
    key(
        "voice.model",
        &["voice", "model"],
        Kind::OptionalPath,
        Applies::Restart,
        "Modelo de dictado",
    ),
    key(
        "voice.language",
        &["voice", "language"],
        Kind::Text,
        Applies::Restart,
        "Idioma del dictado",
    ),
    key(
        "speech.enabled",
        &["speech", "enabled"],
        Kind::Flag,
        Applies::Now,
        "Leer en voz alta el final de cada turno",
    ),
    key(
        "speech.provider",
        &["speech", "provider"],
        Kind::Choice(crate::speech::PROVIDERS),
        Applies::Now,
        "Voz",
    ),
    key("speech.voice", &["speech", "voice"], Kind::OptionalText, Applies::Now, "Nombre de la voz"),
    key("speech.model", &["speech", "model"], Kind::OptionalText, Applies::Now, "Modelo de la voz"),
    key(
        "speech.command",
        &["speech", "command"],
        Kind::OptionalText,
        Applies::Now,
        "Comando que habla",
    ),
    key(
        "speech.language",
        &["speech", "language"],
        Kind::OptionalText,
        Applies::Now,
        "Idioma fijo de la voz",
    ),
    key(
        "speech.summarizer",
        &["speech", "summarizer"],
        Kind::Choice(crate::speech::SUMMARIZERS),
        Applies::Now,
        "Resumen de las respuestas largas",
    ),
    key(
        "speech.summarizer_model",
        &["speech", "summarizer_model"],
        Kind::OptionalText,
        Applies::Now,
        "Modelo del resumen",
    ),
    key(
        "speech.summarizer_command",
        &["speech", "summarizer_command"],
        Kind::OptionalText,
        Applies::Now,
        "Comando que resume",
    ),
    key(
        "speech.listen",
        &["speech", "listen"],
        Kind::Choice(crate::speech::LISTENERS),
        Applies::Now,
        "Quién escucha en una conversación",
    ),
    key(
        "speech.listen_model",
        &["speech", "listen_model"],
        Kind::OptionalText,
        Applies::Now,
        "Modelo que transcribe",
    ),
    key(
        "speech.listen_command",
        &["speech", "listen_command"],
        Kind::OptionalText,
        Applies::Now,
        "Comando que transcribe",
    ),
    key(
        "speech.vertex_project",
        &["speech", "vertex_project"],
        Kind::OptionalText,
        Applies::Now,
        "Proyecto de Google Cloud",
    ),
    key(
        "speech.vertex_location",
        &["speech", "vertex_location"],
        Kind::OptionalText,
        Applies::Now,
        "Región de Vertex AI",
    ),
];

const fn key(
    name: &'static str,
    path: &'static [&'static str],
    kind: Kind,
    applies: Applies,
    label: &'static str,
) -> Key {
    Key { name, path, kind, applies, label }
}

/// The prefix of the dynamic keys `ticket_links.<PREFIX>`.
const TICKET_LINKS: &str = "ticket_links";

/// A setting by its dotted name, `ticket_links.<PREFIX>` included.
pub fn find(name: &str) -> Result<Found, String> {
    if let Some(key) = KEYS.iter().find(|k| k.name == name) {
        return Ok(Found::Key(*key));
    }
    if let Some(prefix) = name.strip_prefix(TICKET_LINKS).and_then(|r| r.strip_prefix('.')) {
        check_prefix(prefix)?;
        return Ok(Found::TicketLink(prefix.to_string()));
    }
    Err(format!("no conozco la clave «{name}»; `hangar config list` muestra todas"))
}

/// What [`find`] found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    Key(Key),
    /// `ticket_links.<PREFIX>`: the tracker of the tickets with that prefix.
    TicketLink(String),
}

fn check_prefix(prefix: &str) -> Result<(), String> {
    match !prefix.is_empty() && prefix.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        true => Ok(()),
        false => Err(format!("«{prefix}» no es un prefijo de ticket: letras, números y _")),
    }
}

/// The default of a setting, as JSON.
pub fn default_value(key: &Key) -> Value {
    let home = crate::config::home();
    match key.name {
        "appearance.theme" => "dark".into(),
        "appearance.font" => DEFAULT_FAMILY.into(),
        "appearance.font_size" => number(DEFAULT_SIZE),
        "agents.command" => "claude".into(),
        "agents.default" => "claude".into(),
        "workspaces.dir" => path_value(&home.join("orca").join("workspaces")),
        "workspaces.chats_dir" => path_value(&home.join("hangar-chats")),
        "workspaces.repos" => Value::Array(Vec::new()),
        "behavior.default_view" => "chat".into(),
        "behavior.chat_density" => "cómoda".into(),
        "voice.language" => "es".into(),
        "voice.binary" | "voice.model" => "".into(),
        "speech.provider" => crate::speech::PROVIDERS[0].into(),
        "speech.summarizer" => crate::speech::SUMMARIZERS[0].into(),
        "speech.listen" => crate::speech::LISTENERS[0].into(),
        "speech.vertex_location" => crate::speech::DEFAULT_VERTEX_LOCATION.into(),
        name if name.starts_with("speech.") && name != "speech.enabled" => "".into(),
        _ => Value::Bool(false),
    }
}

fn path_value(path: &Path) -> Value {
    Value::String(path.to_string_lossy().into_owned())
}

fn number(text: &str) -> Value {
    text.parse::<f64>()
        .ok()
        .and_then(serde_json::Number::from_f64)
        .map(|n| match n.as_f64() {
            Some(f) if f.fract() == 0.0 => Value::from(f as i64),
            _ => Value::Number(n),
        })
        .unwrap_or(Value::Null)
}

/// The family and size of a font description: `"JetBrains Mono 11"` is
/// (`"JetBrains Mono"`, `Some("11")`).
pub fn split_font(description: &str) -> (String, Option<String>) {
    let description = description.trim();
    match description.rsplit_once(' ') {
        Some((family, size)) if is_size(size) => (family.trim().to_string(), Some(size.into())),
        _ => (description.to_string(), None),
    }
}

fn is_size(word: &str) -> bool {
    let number = word.strip_suffix("px").unwrap_or(word);
    !number.is_empty() && number.parse::<f32>().is_ok()
}

/// The value at `path` of `doc`, when it is there.
fn at<'a>(doc: &'a Value, path: &[&str]) -> Option<&'a Value> {
    path.iter().try_fold(doc, |value, step| value.get(*step))
}

/// A setting's value: the one in `doc`, or its default when `doc` does not set it.
pub fn get(doc: &Value, found: &Found) -> Value {
    match found {
        Found::TicketLink(prefix) => {
            at(doc, &[TICKET_LINKS, prefix]).cloned().unwrap_or_else(|| "".into())
        }
        Found::Key(key) => get_key(doc, key),
    }
}

fn get_key(doc: &Value, key: &Key) -> Value {
    let font = || at(doc, &["font"]).and_then(Value::as_str).map(split_font);
    match key.kind {
        Kind::FontFamily => font().map(|(family, _)| family.into()),
        Kind::FontSize => font().and_then(|(_, size)| size).map(|size| number(&size)),
        _ if key.name == "behavior.default_view" => {
            let chat: crate::config::ChatRecord = at(doc, &["chat"])
                .and_then(|c| serde_json::from_value(c.clone()).ok())
                .unwrap_or_default();
            Some(if chat.opens_in_chat() { "chat" } else { "terminal" }.into())
        }
        _ => at(doc, key.path).filter(|v| !v.is_null()).cloned(),
    }
    .filter(|v| v.as_str() != Some(""))
    .unwrap_or_else(|| default_value(key))
}

/// Whether `doc` sets the setting itself instead of leaving its default.
pub fn is_set(doc: &Value, found: &Found) -> bool {
    match found {
        Found::TicketLink(prefix) => at(doc, &[TICKET_LINKS, prefix]).is_some(),
        Found::Key(key) => match key.kind {
            Kind::FontFamily => at(doc, &["font"])
                .and_then(Value::as_str)
                .is_some_and(|f| split_font(f).0 != DEFAULT_FAMILY),
            Kind::FontSize => at(doc, &["font"])
                .and_then(Value::as_str)
                .and_then(|f| split_font(f).1)
                .is_some_and(|s| s != DEFAULT_SIZE),
            _ => at(doc, key.path).is_some_and(|v| !v.is_null() && v.as_str() != Some("")),
        },
    }
}

/// A value as `hangar config get` prints it: text bare, anything else as JSON.
pub fn show(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// One row of `hangar config list`.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub name: String,
    pub value: Value,
    pub default: Value,
    pub set: bool,
    pub applies: Applies,
}

/// Every setting of `doc`, the ticket links last.
pub fn list(doc: &Value) -> Vec<Row> {
    let mut rows: Vec<Row> = KEYS
        .iter()
        .map(|key| {
            let found = Found::Key(*key);
            Row {
                name: key.name.into(),
                value: get(doc, &found),
                default: default_value(key),
                set: is_set(doc, &found),
                applies: key.applies,
            }
        })
        .collect();
    if let Some(links) = at(doc, &[TICKET_LINKS]).and_then(Value::as_object) {
        for (prefix, url) in links {
            rows.push(Row {
                name: format!("{TICKET_LINKS}.{prefix}"),
                value: url.clone(),
                default: "".into(),
                set: true,
                applies: Applies::Now,
            });
        }
    }
    rows
}

/// Reads `raw`, a value typed for `found`, and checks it: the JSON to write.
pub fn parse(doc: &Value, found: &Found, raw: &str) -> Result<Value, String> {
    let raw = raw.trim();
    let key = match found {
        Found::TicketLink(_) => return check_url(raw).map(|()| raw.into()),
        Found::Key(key) => key,
    };
    let value = match key.kind {
        Kind::Text if raw.is_empty() => return Err(format!("{} no puede quedar vacío", key.name)),
        Kind::Text => Value::String(raw.into()),
        Kind::Path => Value::String(absolute(raw, key.name)?),
        Kind::OptionalPath if raw.is_empty() => Value::String(String::new()),
        Kind::OptionalPath => Value::String(absolute(raw, key.name)?),
        Kind::OptionalText if raw.contains(char::is_control) => {
            return Err(format!("{} es una sola línea", key.name));
        }
        Kind::OptionalText => Value::String(raw.into()),
        Kind::Flag => Value::Bool(flag(raw).ok_or_else(|| {
            format!("{} es sí o no: true, false, on, off, sí o no; no «{raw}»", key.name)
        })?),
        Kind::Choice(choices) => {
            Value::String(choice(raw, choices).ok_or_else(|| {
                format!("{} es uno de {}; no «{raw}»", key.name, choices.join(", "))
            })?)
        }
        Kind::FontFamily if raw.is_empty() => return Err("la fuente no puede quedar vacía".into()),
        Kind::FontFamily if split_font(raw).1.is_some() => {
            return Err("el tamaño va aparte, en appearance.font_size".into());
        }
        Kind::FontFamily => Value::String(raw.into()),
        Kind::FontSize => {
            let size: f32 = raw.parse().map_err(|_| format!("«{raw}» no es un tamaño"))?;
            let (low, high) = FONT_SIZES;
            if !(low..=high).contains(&size) || (size * 2.0).fract() != 0.0 {
                return Err(format!("el tamaño va de {low} a {high}, en pasos de medio punto"));
            }
            number(raw)
        }
        Kind::Agent => {
            check_agent(doc, raw)?;
            Value::String(raw.into())
        }
        Kind::Folders => {
            return Err(
                "los repositorios se cambian con `hangar add-project` y `hangar remove-project`"
                    .into(),
            );
        }
        Kind::Url => {
            check_url(raw)?;
            Value::String(raw.into())
        }
    };
    Ok(value)
}

fn flag(raw: &str) -> Option<bool> {
    match raw.to_lowercase().as_str() {
        "true" | "on" | "sí" | "si" | "yes" | "1" => Some(true),
        "false" | "off" | "no" | "0" => Some(false),
        _ => None,
    }
}

/// The choice `raw` names, the accent and English words of the densities included.
fn choice(raw: &str, choices: &[&str]) -> Option<String> {
    let raw = raw.trim().to_lowercase();
    let raw = match raw.as_str() {
        "comoda" | "comfortable" => "cómoda",
        "compact" => "compacta",
        other => other,
    };
    choices.iter().find(|c| **c == raw).map(|c| c.to_string())
}

fn absolute(raw: &str, name: &str) -> Result<String, String> {
    let path = match raw.strip_prefix("~") {
        Some(rest) if rest.is_empty() || rest.starts_with(['/', '\\']) => {
            crate::config::home().join(rest.trim_start_matches(['/', '\\']))
        }
        _ => PathBuf::from(raw),
    };
    match path.is_absolute() {
        true => Ok(path.to_string_lossy().into_owned()),
        false => Err(format!("{name} tiene que ser una ruta completa, como ~/orca/workspaces")),
    }
}

fn check_url(raw: &str) -> Result<(), String> {
    let web = raw.starts_with("https://") || raw.starts_with("http://");
    match web && raw.contains("{key}") {
        true => Ok(()),
        false => Err(format!(
            "«{raw}» no es la dirección de un tracker: empieza con https:// y lleva {{key}} \
             donde va la clave del ticket"
        )),
    }
}

fn check_agent(doc: &Value, id: &str) -> Result<(), String> {
    if id == "claude" {
        return Ok(());
    }
    let config: Config = serde_json::from_value(doc.clone()).map_err(|e| e.to_string())?;
    let registry = config.registry();
    match id != crate::pane::SHELL && registry.get(id).is_some() {
        true => Ok(()),
        false => {
            let ids: Vec<&str> = registry.all().iter().map(|p| p.id.as_str()).collect();
            Err(format!("no conozco el agente «{id}»: uno de {}", ids.join(", ")))
        }
    }
}

fn object(value: &mut Value) -> Result<&mut Map<String, Value>, String> {
    value.as_object_mut().ok_or_else(|| "config.json no es un objeto JSON".to_string())
}

/// Writes `value` at the setting's place in `doc`, making the sections it needs.
fn put(doc: &mut Value, path: &[&str], value: Value) -> Result<(), String> {
    let (last, parents) = path.split_last().ok_or("una clave sin lugar")?;
    let mut here = object(doc)?;
    for step in parents {
        let entry = here.entry(step.to_string()).or_insert_with(|| Value::Object(Map::new()));
        if !entry.is_object() {
            *entry = Value::Object(Map::new());
        }
        here = object(entry)?;
    }
    here.insert(last.to_string(), value);
    Ok(())
}

/// Takes the setting out of `doc`, and a section it leaves empty.
fn take(doc: &mut Value, path: &[&str]) {
    let Some((last, parents)) = path.split_last() else { return };
    let emptied = {
        let mut here = &mut *doc;
        for step in parents {
            match here.get_mut(*step) {
                Some(next) => here = next,
                None => return,
            }
        }
        match here.as_object_mut() {
            Some(section) => {
                section.remove(*last);
                section.is_empty()
            }
            None => false,
        }
    };
    if emptied && !parents.is_empty() {
        take(doc, parents);
    }
}

/// `hangar config set`: checks `raw` and writes it into `doc`, then checks that the whole
/// config still reads.
pub fn set(doc: &mut Value, found: &Found, raw: &str) -> Result<(), String> {
    let value = parse(doc, found, raw)?;
    match found {
        Found::TicketLink(prefix) => put(doc, &[TICKET_LINKS, prefix], value)?,
        Found::Key(key) => match key.kind {
            Kind::FontFamily | Kind::FontSize => {
                let current = at(doc, &["font"]).and_then(Value::as_str).map(split_font);
                let (family, size) = current.unwrap_or_default();
                let family = if family.is_empty() { DEFAULT_FAMILY.into() } else { family };
                let size = size.unwrap_or_else(|| DEFAULT_SIZE.into());
                let font = match key.kind {
                    Kind::FontFamily => format!("{} {size}", show(&value)),
                    _ => format!("{family} {}", show(&value)),
                };
                put(doc, &["font"], font.into())?;
            }
            Kind::OptionalPath | Kind::OptionalText if value.as_str() == Some("") => {
                take(doc, key.path)
            }
            _ if key.name == "agents.default" && value.as_str() == Some("claude") => {
                take(doc, key.path)
            }
            _ => put(doc, key.path, value)?,
        },
    }
    read(doc).map(|_| ())
}

/// `hangar config unset`: takes the setting out of `doc`, so its default applies.
pub fn unset(doc: &mut Value, found: &Found) -> Result<(), String> {
    match found {
        Found::TicketLink(prefix) => take(doc, &[TICKET_LINKS, prefix]),
        Found::Key(key) if key.kind == Kind::Folders => {
            return Err(
                "los repositorios se cambian con `hangar add-project` y `hangar remove-project`"
                    .into(),
            );
        }
        Found::Key(key) => match key.kind {
            Kind::FontFamily | Kind::FontSize => {
                let (family, size) =
                    at(doc, &["font"]).and_then(Value::as_str).map(split_font).unwrap_or_default();
                let font = match key.kind {
                    Kind::FontFamily => size.map(|s| format!("{DEFAULT_FAMILY} {s}")),
                    _ => (!family.is_empty() && family != DEFAULT_FAMILY)
                        .then(|| format!("{family} {DEFAULT_SIZE}")),
                };
                let default = format!("{DEFAULT_FAMILY} {DEFAULT_SIZE}");
                match font.filter(|font| *font != default) {
                    Some(font) => put(doc, &["font"], font.into())?,
                    None => take(doc, &["font"]),
                }
            }
            _ if key.name == "behavior.default_view" => {
                take(doc, key.path);
                take(doc, &["chat", "terminal_first"]);
            }
            _ => take(doc, key.path),
        },
    }
    read(doc).map(|_| ())
}

/// The config `doc` holds, or why it does not read.
pub fn read(doc: &Value) -> Result<Config, String> {
    serde_json::from_value(doc.clone()).map_err(|e| format!("config.json no se puede leer: {e}"))
}

/// What is wrong with a `config.json`: where, when it is known, and what.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub line: Option<usize>,
    pub column: Option<usize>,
    /// The setting, when the problem is one setting's value.
    pub key: Option<String>,
    pub message: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "config.json")?;
        if let Some(line) = self.line {
            write!(f, ", línea {line}")?;
        }
        if let Some(column) = self.column {
            write!(f, ", columna {column}")?;
        }
        if let Some(key) = &self.key {
            write!(f, " ({key})")?;
        }
        write!(f, ": {}", self.message)
    }
}

/// Checks the text of a `config.json` written by hand: that it is JSON, that it reads as a
/// config and that every setting's value follows its rules. Only the settings that differ
/// from `previous`, the last config that passed, are held to the rules, so a value an older
/// version accepted does not block every later edit.
pub fn check_text(text: &str, previous: Option<&Value>) -> Result<(Value, Config), Problem> {
    let doc: Value = serde_json::from_str(text).map_err(|e| Problem {
        line: Some(e.line()),
        column: Some(e.column()),
        key: None,
        message: plain_error(&e),
    })?;
    if !doc.is_object() {
        return Err(Problem {
            line: Some(1),
            column: Some(1),
            key: None,
            message: "tiene que ser un objeto JSON, entre { y }".into(),
        });
    }
    let config = serde_json::from_str::<Config>(text).map_err(|e| Problem {
        line: Some(e.line()),
        column: Some(e.column()),
        key: None,
        message: plain_error(&e),
    })?;
    for key in KEYS {
        let changed = previous.is_none_or(|before| at(before, key.path) != at(&doc, key.path));
        let Some(value) = at(&doc, key.path).filter(|_| changed) else { continue };
        if let Err(message) = check_value(&doc, key, value) {
            return Err(Problem {
                line: line_of(text, key.path.last().copied().unwrap_or_default()),
                column: None,
                key: Some(key.name.into()),
                message,
            });
        }
    }
    Ok((doc, config))
}

/// A stored value against its setting's rules.
fn check_value(doc: &Value, key: &Key, value: &Value) -> Result<(), String> {
    let text = match value {
        Value::Null => return Ok(()),
        Value::String(text) => text.clone(),
        Value::Bool(_) | Value::Array(_) => return Ok(()),
        other => other.to_string(),
    };
    match key.kind {
        Kind::FontFamily | Kind::FontSize => {
            let (family, size) = split_font(&text);
            if family.is_empty() {
                return Err("la fuente no tiene nombre".into());
            }
            match size {
                Some(size) if !size.ends_with("px") => {
                    parse(doc, &Found::Key(*key_named("appearance.font_size")), &size).map(|_| ())
                }
                _ => Ok(()),
            }
        }
        Kind::OptionalPath | Kind::OptionalText if text.is_empty() => Ok(()),
        _ => parse(doc, &Found::Key(*key), &text).map(|_| ()),
    }
}

fn key_named(name: &str) -> &'static Key {
    KEYS.iter().find(|k| k.name == name).unwrap_or(&KEYS[0])
}

/// The first line of `text` that names `field` as a key.
fn line_of(text: &str, field: &str) -> Option<usize> {
    let quoted = format!("\"{field}\"");
    text.lines().position(|line| line.contains(&quoted)).map(|at| at + 1)
}

/// A serde error without the "at line x column y" its `Display` adds, which [`Problem`] says.
fn plain_error(e: &serde_json::Error) -> String {
    let text = e.to_string();
    match text.rfind(" at line ") {
        Some(cut) => text[..cut].to_string(),
        None => text,
    }
}

/// `hangar config agents add` and the settings screen's "Agregar": adds an agent with its
/// program, or changes the program and name of the one with that id. Other fields an entry
/// already has stay.
pub fn add_agent(
    doc: &mut Value,
    id: &str,
    program: &str,
    name: Option<&str>,
) -> Result<(), String> {
    let id = id.trim();
    let valid = !id.is_empty()
        && id != crate::pane::SHELL
        && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if !valid {
        return Err(format!("«{id}» no sirve de id: letras, números, - y _, y no `shell`"));
    }
    let program = program.trim();
    if program.is_empty() {
        return Err("falta el comando que lo arranca".into());
    }
    let root = object(doc)?;
    let agents = root.entry("agents").or_insert_with(|| Value::Array(Vec::new()));
    if !agents.is_array() {
        *agents = Value::Array(Vec::new());
    }
    let list = agents.as_array_mut().ok_or("\"agents\" no es una lista")?;
    let at = list.iter().position(|entry| entry["id"].as_str() == Some(id));
    let entry = match at {
        Some(at) => &mut list[at],
        None => {
            list.push(serde_json::json!({ "id": id }));
            list.last_mut().ok_or("no pude agregarlo")?
        }
    };
    let fields = object(entry)?;
    fields.insert("program".into(), program.into());
    match name.map(str::trim).filter(|n| !n.is_empty()) {
        Some(name) => {
            fields.insert("name".into(), name.into());
        }
        None if at.is_none() => {
            fields.insert("name".into(), id.into());
        }
        None => {}
    }
    read(doc).map(|_| ())
}

/// Takes the entry of `id` out of `"agents"`: an added agent goes away, a built-in one goes
/// back to how Hangar ships it. A default agent that was this one goes back to Claude Code.
/// `false` when there was no entry.
pub fn remove_agent(doc: &mut Value, id: &str) -> Result<bool, String> {
    let root = object(doc)?;
    let Some(list) = root.get_mut("agents").and_then(Value::as_array_mut) else {
        return Ok(false);
    };
    let before = list.len();
    list.retain(|entry| entry["id"].as_str() != Some(id));
    let removed = list.len() != before;
    if list.is_empty() {
        root.remove("agents");
    }
    let builtin = crate::agent::Registry::builtin().get(id).is_some();
    if removed && !builtin && root.get("default_agent").and_then(Value::as_str) == Some(id) {
        root.remove("default_agent");
    }
    read(doc).map(|_| removed)
}

/// Every top-level key `reset` leaves alone: the sessions and what only the daemon writes,
/// the projects with their icons and logos, and the saved views.
const KEPT_ON_RESET: &[&str] = &[
    "panes", "snoozes", "quiet", "phone", "repos", "icons", "logos", "views", "filters", "pinned",
    "expanded",
];

/// "Restablecer": every setting back to its default, keeping the sessions, the projects and
/// the saved views.
pub fn reset(doc: &Value) -> Result<Value, String> {
    let mut fresh = serde_json::to_value(Config::defaults()).map_err(|e| e.to_string())?;
    let (Some(fields), Some(old)) = (fresh.as_object_mut(), doc.as_object()) else {
        return Err("config.json no es un objeto JSON".into());
    };
    for key in KEPT_ON_RESET {
        match old.get(*key) {
            Some(value) => fields.insert(key.to_string(), value.clone()),
            None => fields.remove(*key),
        };
    }
    read(&fresh).map(|_| fresh)
}

/// Applies `change` to `config` through its JSON, the way the CLI changes the file, so the
/// window's settings screen shares every rule above.
pub fn edit<T>(
    config: &mut Config,
    change: impl FnOnce(&mut Value) -> Result<T, String>,
) -> Result<T, String> {
    let mut doc = serde_json::to_value(&*config).map_err(|e| e.to_string())?;
    let answer = change(&mut doc)?;
    *config = read(&doc)?;
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn base() -> Value {
        json!({"repos": [], "workspaces_dir": "/w", "command": "claude"})
    }

    fn found(name: &str) -> Found {
        find(name).unwrap()
    }

    #[test]
    fn a_set_key_reads_back_and_an_unset_one_gives_its_default() {
        let mut doc = base();
        assert_eq!(get(&doc, &found("appearance.theme")), json!("dark"));
        set(&mut doc, &found("appearance.theme"), "light").unwrap();
        assert_eq!(doc["theme"], "light");
        assert_eq!(get(&doc, &found("appearance.theme")), json!("light"));
        unset(&mut doc, &found("appearance.theme")).unwrap();
        assert!(doc.get("theme").is_none());
        assert_eq!(doc, base(), "nothing else was touched");
    }

    #[test]
    fn speech_settings_are_off_by_default_and_an_empty_text_unsets() {
        let mut doc = base();
        assert_eq!(get(&doc, &found("speech.enabled")), json!(false));
        assert_eq!(get(&doc, &found("speech.provider")), json!("system"));
        assert_eq!(get(&doc, &found("speech.summarizer")), json!("none"));
        set(&mut doc, &found("speech.enabled"), "on").unwrap();
        set(&mut doc, &found("speech.provider"), "elevenlabs").unwrap();
        set(&mut doc, &found("speech.voice"), "Achird").unwrap();
        assert!(set(&mut doc, &found("speech.provider"), "polly").is_err());
        let config = read(&doc).unwrap();
        assert!(config.speech.enabled && config.speech.provider() == "elevenlabs");
        set(&mut doc, &found("speech.voice"), "").unwrap();
        assert!(doc["speech"].get("voice").is_none());
        unset(&mut doc, &found("speech.enabled")).unwrap();
        unset(&mut doc, &found("speech.provider")).unwrap();
        assert_eq!(doc, base(), "the section goes with its last key");
    }

    #[test]
    fn a_wrong_value_is_refused_with_what_it_takes() {
        let mut doc = base();
        let err = set(&mut doc, &found("appearance.theme"), "purple").unwrap_err();
        assert!(err.contains("dark, light"), "{err}");
        let err = set(&mut doc, &found("behavior.hide_rails"), "maybe").unwrap_err();
        assert!(err.contains("sí o no"), "{err}");
        let err = set(&mut doc, &found("appearance.font_size"), "300").unwrap_err();
        assert!(err.contains("de 6 a 72"), "{err}");
        let err = set(&mut doc, &found("workspaces.dir"), "relative/dir").unwrap_err();
        assert!(err.contains("ruta completa"), "{err}");
        let err = set(&mut doc, &found("agents.default"), "nadie").unwrap_err();
        assert!(err.contains("no conozco el agente"), "{err}");
        let err = set(&mut doc, &found("agents.command"), " ").unwrap_err();
        assert!(err.contains("vacío"), "{err}");
        assert!(find("appearance.colour").is_err());
        assert_eq!(doc, base(), "a refused value changes nothing");
    }

    #[test]
    fn the_font_halves_are_set_apart() {
        let mut doc = base();
        set(&mut doc, &found("appearance.font_size"), "13").unwrap();
        assert_eq!(doc["font"], "JetBrains Mono 13");
        set(&mut doc, &found("appearance.font"), "Fira Code").unwrap();
        assert_eq!(doc["font"], "Fira Code 13");
        assert_eq!(get(&doc, &found("appearance.font_size")), json!(13));
        assert!(set(&mut doc, &found("appearance.font"), "Fira Code 12").is_err());
        unset(&mut doc, &found("appearance.font_size")).unwrap();
        assert_eq!(doc["font"], "Fira Code 11");
        unset(&mut doc, &found("appearance.font")).unwrap();
        assert!(doc.get("font").is_none());
    }

    #[test]
    fn nested_keys_make_and_drop_their_section() {
        let mut doc = base();
        set(&mut doc, &found("behavior.default_view"), "Terminal").unwrap();
        assert_eq!(doc["chat"], json!({"default_view": "terminal"}));
        set(&mut doc, &found("behavior.chat_density"), "comoda").unwrap();
        assert_eq!(doc["chat"]["density"], "cómoda");
        unset(&mut doc, &found("behavior.chat_density")).unwrap();
        unset(&mut doc, &found("behavior.default_view")).unwrap();
        assert!(doc.get("chat").is_none(), "an empty section is dropped");
    }

    #[test]
    fn a_ticket_link_needs_a_web_address_with_its_key() {
        let mut doc = base();
        let link = found("ticket_links.ABC");
        assert!(set(&mut doc, &link, "tracker.example.com").is_err());
        set(&mut doc, &link, "https://tracker.example.com/browse/{key}").unwrap();
        assert_eq!(get(&doc, &link), json!("https://tracker.example.com/browse/{key}"));
        assert!(list(&doc).iter().any(|r| r.name == "ticket_links.ABC"));
        assert!(find("ticket_links.a b").is_err());
    }

    #[test]
    fn agents_are_added_changed_and_removed_keeping_their_other_fields() {
        let mut doc = base();
        doc["agents"] = json!([{"id": "codex", "launch": {"resume_last": "{program} resume"}}]);
        add_agent(&mut doc, "codex", "codex --fast", None).unwrap();
        assert_eq!(doc["agents"][0]["launch"]["resume_last"], "{program} resume");
        assert_eq!(doc["agents"][0]["program"], "codex --fast");
        add_agent(&mut doc, "mine", "my-agent", Some("Mi agente")).unwrap();
        set(&mut doc, &found("agents.default"), "mine").unwrap();
        assert_eq!(read(&doc).unwrap().default_run().as_deref(), Some("mine"));
        assert!(add_agent(&mut doc, "shell", "bash", None).is_err());
        assert!(add_agent(&mut doc, "a b", "x", None).is_err());
        assert!(remove_agent(&mut doc, "mine").unwrap());
        assert!(doc.get("default_agent").is_none(), "its default went with it");
        assert!(!remove_agent(&mut doc, "mine").unwrap());
        assert!(remove_agent(&mut doc, "codex").unwrap());
        assert!(doc.get("agents").is_none());
    }

    #[test]
    fn claude_as_the_default_agent_leaves_the_configured_command() {
        let mut doc = base();
        set(&mut doc, &found("agents.default"), "codex").unwrap();
        assert_eq!(read(&doc).unwrap().default_run().as_deref(), Some("codex"));
        set(&mut doc, &found("agents.default"), "claude").unwrap();
        assert!(doc.get("default_agent").is_none());
        assert_eq!(read(&doc).unwrap().default_run(), None);
    }

    #[test]
    fn a_hand_edit_that_does_not_read_says_where() {
        let text = "{\n  \"repos\": [],\n  \"workspaces_dir\": \"/w\",\n  \"command\": \"x\",\n}";
        let problem = check_text(text, None).unwrap_err();
        assert_eq!(problem.line, Some(5));
        assert!(problem.to_string().starts_with("config.json, línea 5"), "{problem}");
        let typed = "{\n  \"repos\": [],\n  \"workspaces_dir\": \"/w\",\n  \"command\": 5\n}";
        let problem = check_text(typed, None).unwrap_err();
        assert_eq!(problem.line, Some(4), "{problem}");
        let themed = "{\"repos\": [], \"workspaces_dir\": \"/w\", \"command\": \"x\",\n\"theme\": \"purple\"}";
        let problem = check_text(themed, None).unwrap_err();
        assert_eq!((problem.line, problem.key.as_deref()), (Some(2), Some("appearance.theme")));
        assert!(check_text("[]", None).is_err());
    }

    #[test]
    fn a_value_the_last_good_config_had_is_not_held_against_an_edit() {
        let old = json!({"repos": [], "workspaces_dir": "/w", "command": "x",
            "chat": {"density": "otra"}});
        let edited = r#"{"repos": [], "workspaces_dir": "/w", "command": "y",
            "chat": {"density": "otra"}}"#;
        assert!(check_text(edited, Some(&old)).is_ok());
        assert!(check_text(edited, None).is_err(), "new, it is checked");
    }

    #[test]
    fn reset_keeps_the_sessions_projects_and_views() {
        let doc = json!({"repos": ["/r"], "workspaces_dir": "/elsewhere", "command": "mine",
            "theme": "light", "views": [{"name": "v"}], "panes": [{"id": "a", "cwd": "/r"}],
            "phone": {"enabled": true, "port": 1, "token": "t"}});
        let fresh = reset(&doc).unwrap();
        assert_eq!(fresh["command"], "claude");
        assert!(fresh.get("theme").is_none());
        assert_eq!(fresh["repos"], json!(["/r"]));
        assert_eq!(fresh["views"], doc["views"]);
        assert_eq!(fresh["panes"][0]["id"], "a");
        assert_eq!(fresh["phone"], doc["phone"]);
    }

    /// S12: a config with every section the file has today loads, and saved back it is the
    /// same JSON except the edited key; unknown keys stay.
    #[test]
    fn a_full_config_saves_back_unchanged_except_the_edited_key() {
        let full = json!({
            "repos": ["/r/a"],
            "workspaces_dir": "/w",
            "command": "claude-accounts-wrapper",
            "font": "Iosevka 12",
            "expanded": ["/r/a"],
            "icons": {"/r/a": "🚀"},
            "logos": {"/r/a": "/c/logos/a.png"},
            "ticket_links": {"ABC": "https://tracker.example.com/browse/{key}"},
            "agents": [{"id": "codex", "launch": {"resume_last": "{program} resume --last"}}],
            "views": [{"name": "mine", "project": null, "state": null, "states": ["working"],
                "unread": true, "sort": "recent", "group": "project",
                "hide_default_branch": false, "hide_detached": false, "only_waiting": false}],
            "pinned": ["a"],
            "filters": {"name": "", "project": null, "state": null, "states": [],
                "unread": false, "sort": "", "group": "", "hide_default_branch": false,
                "hide_detached": false, "only_waiting": false},
            "panes": [{"id": "a", "cwd": "/w/a", "name": "x", "paused": false, "unread": false,
                "claude_session": null, "chatting": true, "run": "codex", "agent": "codex"}],
            "phone": {"enabled": true, "port": 4477, "token": "tok"},
            "voice": {"binary": null, "model": null, "language": "en"},
            "chats_dir": "/c",
            "snoozes": {"a": {"until_ms": 9, "state": "done"}},
            "quiet": {"until_ms": null},
            "chat": {"density": "compacta", "hide_rails": true},
            "browser_view": true,
            "terminal": {"allow_clipboard_write": true},
            "theme": "dark",
            "default_agent": "codex",
            "a_future_setting": {"kept": [1, 2]}
        });
        let mut config: Config = serde_json::from_value(full.clone()).unwrap();
        let saved = serde_json::to_value(&config).unwrap();
        assert_eq!(saved, full, "a load and a save change nothing");
        edit(&mut config, |doc| set(doc, &found("appearance.theme"), "light")).unwrap();
        let mut expected = full.clone();
        expected["theme"] = json!("light");
        assert_eq!(serde_json::to_value(&config).unwrap(), expected);
    }
}
