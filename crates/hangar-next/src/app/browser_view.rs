//! "Navegador": the browser a session's tools drive (the one the Playwright MCP server
//! launched), live inside the session's pane. A row of its tabs, the shown tab's title and
//! address, "Ver la ventana" to bring the real window forward, and the picture, scaled to
//! fit. The view only watches: clicks on the picture do nothing. Its worker runs only while
//! a pane shows it (see `crate::browser`), so a closed view costs nothing.

use iced::widget::{button, column, container, image, row, scrollable, text};
use iced::{Border, Color, ContentFit, Element, Length, Task};
use std::collections::{HashMap, HashSet};

use super::shell::{centered, fill, flat_button, hover_tip, tip_box};
use super::{App, Message, UI_STRONG, color};
use crate::browser::{self, Event, Request, Requests, Status, cdp};
use crate::typography as ty;

/// What the window holds for the browser views.
#[derive(Default)]
pub struct Browsers {
    /// Sessions whose pane shows the browser instead of their terminal or conversation.
    shown: HashSet<String>,
    views: HashMap<String, View>,
}

/// One session's view, as its worker last described it.
#[derive(Default)]
pub struct View {
    status: Option<Status>,
    pages: Vec<cdp::Page>,
    showing: Option<String>,
    frame: Option<image::Handle>,
    requests: Option<Requests>,
}

#[derive(Clone, Debug)]
pub enum Msg {
    /// The "Navegador" button: show the session's browser, or go back.
    Toggle(String),
    Event(String, Event),
    /// A tab of the row was picked.
    Show(String, String),
    /// "Ver la ventana".
    Front(String),
    /// "Ver el navegador de los agentes" in Opciones, turned on or off.
    Setting(bool),
}

/// The Opciones toggle's label, which the empty view names.
pub const SETTING: &str = "Ver el navegador de los agentes";
/// Its tooltip: what it does and what it costs.
pub const SETTING_TIP: &str = "Las sesiones nuevas abren el navegador de Playwright con un puerto \
    local que Hangar mira y que cualquier programa de esta máquina podría usar para manejarlo";

impl App {
    /// Whether new sessions open their browser with a port the view can watch.
    pub(super) fn browser_setting(&self) -> bool {
        self.config.as_ref().is_some_and(|c| c.browser_view)
    }

    /// Whether the session's pane shows its browser.
    pub(super) fn browser_on(&self, id: &str) -> bool {
        self.browsers.shown.contains(id)
    }

    /// Closes the focused session's browser view; true when it was open. A mode key or "back"
    /// goes to the mode under it.
    pub(super) fn leave_browser(&mut self) -> bool {
        let Some(id) = self.focused().map(String::from) else { return false };
        self.browsers.shown.remove(&id)
    }

    pub(super) fn browser_message(&mut self, msg: Msg) -> Task<Message> {
        match msg {
            Msg::Toggle(id) => {
                if !self.browsers.shown.remove(&id) {
                    self.browsers.shown.insert(id.clone());
                    self.browsers.views.entry(id).or_default();
                }
            }
            Msg::Event(id, event) => {
                // A late event of a view that was closed meanwhile.
                if !self.browsers.shown.contains(&id) {
                    return Task::none();
                }
                let view = self.browsers.views.entry(id).or_default();
                match event {
                    Event::Ready(requests) => view.requests = Some(requests),
                    Event::Status(status) => {
                        if status != Status::Watching {
                            view.frame = None;
                            view.pages.clear();
                        }
                        view.status = Some(status);
                    }
                    Event::Pages { pages, showing } => {
                        view.pages = pages;
                        view.showing = showing;
                    }
                    Event::Frame { page, image, .. } => {
                        if view.showing.as_deref() == Some(page.as_str()) {
                            view.frame = Some(image);
                        }
                    }
                }
            }
            Msg::Show(id, page) => {
                if let Some(view) = self.browsers.views.get_mut(&id) {
                    if view.showing.as_deref() != Some(page.as_str()) {
                        view.frame = None;
                    }
                    view.showing = Some(page.clone());
                    if let Some(requests) = &view.requests {
                        requests.send(Request::Show(page));
                    }
                }
            }
            Msg::Front(id) => {
                if let Some(requests) =
                    self.browsers.views.get(&id).and_then(|v| v.requests.as_ref())
                {
                    requests.send(Request::Front);
                }
            }
            Msg::Setting(on) => self.save(|c| c.browser_view = on),
        }
        Task::none()
    }

    /// One worker per browser view a pane shows, none while the window is minimized.
    pub(super) fn browser_watches(&self) -> Vec<browser::Watch> {
        let Some(link) = self.daemon() else { return Vec::new() };
        if self.minimized {
            return Vec::new();
        }
        let mut watches: Vec<browser::Watch> = Vec::new();
        for (_, slot) in self.panes.iter() {
            let Some(id) = slot.session.as_deref() else { continue };
            if self.browser_on(id) && !watches.iter().any(|w| w.session == id) {
                watches.push(browser::Watch { session: id.to_string(), link: link.clone() });
            }
        }
        watches
    }

    /// The view in the session's pane.
    pub(super) fn browser_view(&self, id: &str) -> Element<'_, Message> {
        let p = &self.palette;
        let empty = View::default();
        let view = self.browsers.views.get(id).unwrap_or(&empty);
        let shown = view.showing.as_deref().and_then(|s| view.pages.iter().find(|pg| pg.id == s));
        let mut tabs = row![].spacing(4);
        for page in &view.pages {
            let active = view.showing.as_deref() == Some(page.id.as_str());
            let label = match page.title.trim() {
                "" => short(&page.url, 28),
                title => short(title, 28),
            };
            let pick = Message::Browser(Msg::Show(id.to_string(), page.id.clone()));
            let tab = button(text(label).size(ty::SMALL).wrapping(text::Wrapping::None))
                .padding([3, 10])
                .on_press(pick)
                .style(move |_, status| button::Style {
                    background: fill(color(match (active, status) {
                        (true, _) => p.bg.base,
                        (false, button::Status::Hovered) => p.bg.hover,
                        _ => p.bg.panel,
                    })),
                    text_color: color(if active { p.text.primary } else { p.text.secondary }),
                    border: Border {
                        color: color(if active { p.accent.default } else { p.border.subtle }),
                        width: 1.0,
                        radius: 4.0.into(),
                    },
                    ..button::Style::default()
                });
            tabs = tabs.push(tab);
        }
        let title = shown.map(|pg| pg.title.clone()).unwrap_or_default();
        let url = shown.map(|pg| pg.url.clone()).unwrap_or_default();
        let front = view.requests.is_some() && shown.is_some();
        let address = row![
            text(title).font(UI_STRONG).size(ty::BODY).wrapping(text::Wrapping::None),
            container(
                text(url)
                    .font(crate::terminal_view::MONO)
                    .size(ty::SMALL)
                    .color(color(p.text.tertiary))
                    .wrapping(text::Wrapping::None)
            )
            .width(Length::Fill)
            .clip(true),
            hover_tip(
                flat_button(
                    "Ver la ventana",
                    front.then(|| Message::Browser(Msg::Front(id.to_string()))),
                    p,
                ),
                tip_box("Traer al frente la ventana real del navegador, con esta pestaña", p),
                iced::widget::tooltip::Position::Bottom,
            ),
            hover_tip(
                flat_button("Cerrar", Some(Message::Browser(Msg::Toggle(id.to_string()))), p),
                tip_box("Volver a la sesión (Ctrl+. v)", p),
                iced::widget::tooltip::Position::Bottom,
            ),
        ]
        .spacing(10)
        .align_y(iced::Alignment::Center);
        let body: Element<'_, Message> = match (&view.frame, &view.status) {
            (Some(frame), _) => container(image(frame.clone()).content_fit(ContentFit::Contain))
                .center(Length::Fill)
                .into(),
            (None, status) => {
                let says = explain(status.as_ref(), self.browser_setting());
                let says = text(says).color(color(p.text.secondary));
                centered(container(says).max_width(520))
            }
        };
        let strip = scrollable(tabs).direction(scrollable::Direction::Horizontal(
            scrollable::Scrollbar::new().width(4).scroller_width(4),
        ));
        column![
            container(column![address, strip].spacing(6)).padding([8, 14]).style(move |_| {
                container::Style {
                    background: fill(color(p.bg.panel)),
                    ..container::Style::default()
                }
            }),
            container(body).padding(8).width(Length::Fill).height(Length::Fill).style(|_| {
                container::Style { background: fill(Color::BLACK), ..container::Style::default() }
            }),
        ]
        .into()
    }
}

/// How to turn the setting on, which the empty view says while it is off.
pub const TURN_ON: &str =
    "Activá 'Ver el navegador de los agentes' en Opciones; se aplica a sesiones nuevas.";

/// What the empty view says, in the window's words; `setting` is whether new sessions open
/// their browser with a port.
pub fn explain(status: Option<&Status>, setting: bool) -> String {
    match status {
        Some(Status::NoPort { program }) if !setting => format!(
            "La sesión tiene {program} abierto, pero sin puerto de depuración, así que Hangar \
             no puede verlo. {TURN_ON}"
        ),
        Some(Status::NoBrowser) if !setting => {
            format!("Esta sesión no abrió ningún navegador que Hangar pueda ver. {TURN_ON}")
        }
        None | Some(Status::Looking) => "Buscando el navegador de esta sesión…".into(),
        Some(Status::Watching) => "Esperando la primera imagen del navegador…".into(),
        Some(Status::NoPages) => "El navegador no tiene ninguna pestaña abierta.".into(),
        Some(Status::NoBrowser) => "Esta sesión no abrió ningún navegador todavía. Cuando Claude \
            use Playwright, su navegador aparece acá solo."
            .into(),
        Some(Status::NoPort { program }) => format!(
            "La sesión tiene {program} abierto, pero sin puerto de depuración, así que Hangar \
             no puede verlo. Las sesiones que Hangar abre de nuevo lo traen; reiniciá esta \
             para que Playwright lo abra con el puerto."
        ),
        Some(Status::Unavailable(why)) => format!("No puedo buscar el navegador: {why}."),
    }
}

/// `text` cut to `max` characters, with an ellipsis.
fn short(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_string(),
    }
}
