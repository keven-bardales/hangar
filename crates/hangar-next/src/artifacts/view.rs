//! How the viewer and the readable link chips are drawn.

use crate::typography as ty;
use hangar_core::artifacts::Format;
use hangar_core::session_links::{Kind, Label};
use iced::widget::{
    Space, button, canvas, column, container, mouse_area, opaque, pin, row, scrollable, stack,
    text, tooltip,
};
use iced::{Border, Element, Length};

use super::super::shell::{elevated, fill, hover_tip, tip_box};
use super::super::sidebar::{heading, menu_row};
use super::super::{App, Message, UI_STRONG, color};
use super::{LinkAction, Mode, Msg};
use crate::icons::{self, Icon};
use crate::terminal_view::{MONO, SYMBOLS};
use crate::tokens::Theme as Palette;

/// What the viewer says when the artifact's file is gone from this machine.
pub const GONE: &str = "El archivo de este artifact ya no está en esta máquina.";

/// The line over the claude.ai page, which shows instead of a copy.
pub const SIGN_IN: &str =
    "La página de claude.ai. La primera vez iniciá sesión acá: Hangar recuerda la sesión.";

/// What the body says where this build cannot show the page inside Hangar.
pub const APART: &str =
    "Esta versión de Hangar no muestra la página adentro: \"Abrir en ventana\" la abre aparte.";

/// What the page's place says until the page covers it.
pub const LOADING: &str = "Cargando la página…";

/// What the viewer says when a document of the session is gone from this machine.
pub const LOCAL_GONE: &str = "Este archivo ya no está en esta máquina.";

/// The id of the "×" on the viewer's tab.
pub const TAB_CLOSE: &str = "artifact-tab-close";

/// A link as T3 draws one: its kind's glyph, faint, then the readable name in the accent,
/// underlined only under the pointer; the full name and the address in the tooltip. A click
/// opens it, an artifact inside Hangar.
pub fn link_chip<'a>(session: &str, label: &Label, p: &'a Palette) -> Element<'a, Message> {
    let body = row![
        text(label.icon).font(SYMBOLS).size(10).color(color(p.text.tertiary)),
        ty::link(label.short.clone(), ty::SMALL, color(p.accent.default)),
    ]
    .spacing(5)
    .align_y(iced::Alignment::Center);
    let open = Message::Artifact(Msg::OpenLink { session: session.into(), url: label.url.clone() });
    let chip = button(body).padding([3, 4]).on_press(open).style(move |_, _| button::Style {
        text_color: color(p.accent.default),
        ..button::Style::default()
    });
    let menu = Msg::LinkMenu(Some((session.into(), label.url.clone())));
    mouse_area(hover_tip(chip, link_tip(label, p), tooltip::Position::Top))
        .on_right_press(Message::Artifact(menu))
        .into()
}

/// The tooltip of a link: the whole name, the address, and what a click does.
pub fn link_tip<'a>(label: &Label, p: &'a Palette) -> Element<'a, Message> {
    let does = if label.kind == Kind::Artifact {
        "Clic: ver en Hangar"
    } else {
        "Clic: abrir en el navegador"
    };
    let mut lines =
        column![text(label.name.clone()).size(ty::SMALL).color(color(p.text.primary))].spacing(2);
    if !label.details.is_empty() {
        let details = label.details.join(" · ");
        lines = lines.push(text(details).size(ty::MICRO).color(color(p.text.secondary)));
    }
    if !label.failed.is_empty() {
        let failed = format!("Fallan: {}", label.failed.join(", "));
        lines = lines.push(text(failed).size(ty::MICRO).color(color(p.status.danger)));
    }
    lines = lines
        .push(text(label.url.clone()).font(MONO).size(ty::MICRO).color(color(p.text.secondary)))
        .push(text(does).size(ty::MICRO).color(color(p.text.tertiary)));
    container(lines)
        .padding([4, 8])
        .max_width(420)
        .style(move |_| container::Style {
            background: fill(color(p.bg.elevated)),
            border: Border { color: color(p.border.default), width: 1.0, radius: 5.0.into() },
            ..container::Style::default()
        })
        .into()
}

/// A link as a row of the Contexto panel: glyph, name, and under it its state and checks,
/// or its kind and what it is about, then where it lives.
pub fn link_row<'a>(session: &str, label: &Label, p: &'a Palette) -> Element<'a, Message> {
    let mut under = row![];
    for (at, part) in label.details.iter().enumerate() {
        if at > 0 {
            under = under.push(text(" · ").size(ty::MICRO).color(color(p.text.tertiary)));
        }
        // The state and checks read first, in the secondary tone; where it lives stays faint.
        let last = at + 1 == label.details.len() && at > 0;
        let tone = if last { p.text.tertiary } else { p.text.secondary };
        under = under.push(
            text(part.clone()).size(ty::MICRO).color(color(tone)).wrapping(text::Wrapping::None),
        );
    }
    let body = row![
        text(label.icon).font(SYMBOLS).size(11).color(color(p.text.tertiary)),
        column![
            text(label.short.clone()).size(ty::SMALL).color(color(p.text.primary)),
            container(under).width(Length::Fill).clip(true),
        ]
        .spacing(1)
        .width(Length::Fill),
    ]
    .spacing(8)
    .align_y(iced::Alignment::Center);
    let open = Message::Artifact(Msg::OpenLink { session: session.into(), url: label.url.clone() });
    let line =
        button(body).padding([4, 6]).width(Length::Fill).on_press(open).style(move |_, status| {
            button::Style {
                background: match status {
                    button::Status::Hovered => fill(color(p.bg.hover)),
                    _ => None,
                },
                text_color: color(p.text.primary),
                border: Border { radius: 4.0.into(), ..Border::default() },
                ..button::Style::default()
            }
        });
    let menu = Msg::LinkMenu(Some((session.into(), label.url.clone())));
    mouse_area(hover_tip(line, link_tip(label, p), tooltip::Position::Left))
        .on_right_press(Message::Artifact(menu))
        .into()
}

impl App {
    /// The right-click menu of a link, where the pointer was: "Abrir", "Abrir en el
    /// navegador", "Copiar enlace" and, for a pull request, issue or ticket, "Copiar clave".
    pub(in crate::app) fn link_menu_view(&self) -> Option<Element<'_, Message>> {
        let p = &self.palette;
        let (_, label, at) = self.artifacts.menu.as_ref()?;
        let item = |name: String, action: LinkAction| {
            menu_row(name, Some(Message::Artifact(Msg::LinkDo(action))), p)
        };
        let open = if label.kind == Kind::Artifact { "Ver en Hangar" } else { "Abrir" };
        let mut items = column![heading("Enlace", p), item(open.into(), LinkAction::Open)]
            .spacing(2)
            .push(item("Abrir en el navegador".into(), LinkAction::Browser))
            .push(item("Copiar enlace".into(), LinkAction::CopyLink));
        if let Some(key) = &label.key {
            items = items.push(item(format!("Copiar clave ({key})"), LinkAction::CopyKey));
        }
        let panel = container(items).padding(8).width(240).style(move |_| elevated(p));
        let close = Message::Artifact(Msg::LinkMenu(None));
        let backdrop = mouse_area(container(Space::new()).width(Length::Fill).height(Length::Fill))
            .on_press(close.clone())
            .on_right_press(close);
        let window = super::super::window_size();
        let x = at.x.min((window.width - 250.0).max(0.0));
        let y = at.y.min((window.height - 180.0).max(0.0));
        Some(iced::widget::stack![backdrop, pin(opaque(panel)).x(x).y(y)].into())
    }
}

/// Whether the viewer shows an HTML page, a copy or the claude.ai one, that a window of its
/// own can show too.
fn page_viewer(viewer: &super::Viewer) -> bool {
    viewer.format == Format::Html
        && viewer.can_format()
        && (viewer.file.is_some() || (viewer.remote && !viewer.local))
}

impl App {
    /// Where the HTML page shows in the viewer's body: the webview is laid over this place,
    /// which says it is loading until the page covers it.
    fn page_place(&self) -> Element<'_, Message> {
        let p = &self.palette;
        if !super::web::INSIDE {
            return text(APART).size(ty::BODY).color(color(p.text.secondary)).into();
        }
        let web = &self.artifacts.web;
        web.mark_drawn();
        let waiting =
            container(text(LOADING).size(ty::BODY).color(color(p.text.tertiary))).padding([4, 0]);
        let place = canvas(super::web::Place { web }).width(Length::Fill).height(Length::Fill);
        // A stack takes its first layer's size, so it is told to fill the body itself.
        stack![waiting, place].width(Length::Fill).height(Length::Fill).into()
    }
}

pub(super) fn action<'a>(
    label: &'a str,
    message: Msg,
    on: bool,
    p: &'a Palette,
) -> Element<'a, Message> {
    button(text(label).size(ty::SMALL))
        .padding([3, 10])
        .on_press(Message::Artifact(message))
        .style(move |_, status| button::Style {
            background: fill(color(match (on, status) {
                (true, _) => p.bg.selected,
                (false, button::Status::Hovered) => p.bg.hover,
                _ => p.bg.elevated,
            })),
            text_color: color(if on { p.text.primary } else { p.text.secondary }),
            border: Border {
                color: color(if on { p.accent.default } else { p.border.subtle }),
                width: 1.0,
                radius: 5.0.into(),
            },
            ..button::Style::default()
        })
        .into()
}

impl App {
    /// The viewer's tab in its pane's tab strip: the artifact's glyph and name, and "×".
    pub(in crate::app) fn artifact_tab(
        &self,
        pane: iced::widget::pane_grid::Pane,
    ) -> Option<Element<'_, Message>> {
        let p = &self.palette;
        let viewer = self.artifacts.viewer.as_ref()?;
        let active = self.artifacts.shown;
        let close = button(icons::icon(Icon::Close, icons::TINY, color(p.text.tertiary)))
            .padding([2, 2])
            .on_press(Message::Artifact(Msg::Close))
            .style(move |_, status| button::Style {
                border: Border { radius: 4.0.into(), ..Border::default() },
                ..crate::controls::ghost(p, status)
            });
        let close = container(close).id(iced::widget::Id::new(TAB_CLOSE));
        let label = row![
            text(viewer.label.icon).font(SYMBOLS).size(10).color(color(p.text.tertiary)),
            text(viewer.label.short.clone()).size(12).wrapping(text::Wrapping::None),
            hover_tip(close, tip_box("Cerrar (Ctrl+W)", p), tooltip::Position::Bottom),
        ]
        .spacing(6)
        .align_y(iced::Alignment::Center);
        // A container, not a button, so a press can start a drag to a pane's edge.
        let tab = container(label).padding([4, 10]).style(move |_| container::Style {
            background: fill(color(if active { p.bg.base } else { p.bg.panel })),
            text_color: Some(color(if active { p.text.primary } else { p.text.secondary })),
            border: Border {
                color: color(if active { p.accent.default } else { p.border.subtle }),
                width: if active { 1.0 } else { 0.0 },
                radius: 4.0.into(),
            },
            ..container::Style::default()
        });
        let views = |msg| Message::Views(super::super::panes::Msg::PressDocument(msg));
        let mut tab = mouse_area(tab)
            .on_press(views(pane))
            .on_release(Message::Views(super::super::panes::Msg::ReleaseDocument))
            .on_middle_press(Message::Artifact(Msg::Close))
            .interaction(iced::mouse::Interaction::Pointer);
        if self.layout.drag.as_ref().is_some_and(|d| d.document && !d.out) {
            tab = tab.on_exit(Message::Views(super::super::panes::Msg::Out));
        }
        Some(hover_tip(tab, link_tip(&viewer.label, p), tooltip::Position::Bottom).into())
    }

    /// The artifact viewer drawn over the main area, only while no pane shows a session to
    /// hold its tab.
    pub(in crate::app) fn artifact_view(&self) -> Option<Element<'_, Message>> {
        if self.viewer_pane().is_some() {
            return None;
        }
        let p = &self.palette;
        let panel = container(self.artifact_body()?)
            .padding(16)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| elevated(p));
        let layer =
            container(opaque(panel)).padding(36).width(Length::Fill).height(Length::Fill).style(
                move |_| container::Style {
                    background: fill(color(p.bg.scrim)),
                    ..container::Style::default()
                },
            );
        Some(mouse_area(layer).into())
    }

    /// The viewer in its tab: the header with "Formateado | Código" and the artifact.
    pub(in crate::app) fn artifact_body(&self) -> Option<Element<'_, Message>> {
        let p = &self.palette;
        let viewer = self.artifacts.viewer.as_ref()?;
        let mut switch = row![].spacing(0);
        if viewer.can_format() {
            switch = switch.push(action(
                "Formateado",
                Msg::Mode(Mode::Formatted),
                viewer.mode == Mode::Formatted,
                p,
            ));
        }
        if viewer.file.is_some() {
            switch =
                switch.push(action("Código", Msg::Mode(Mode::Code), viewer.mode == Mode::Code, p));
        }
        let mut buttons = row![].spacing(6);
        if page_viewer(viewer) {
            buttons = buttons.push(action("Abrir en ventana", Msg::OpenWindow, false, p));
        }
        if viewer.local {
            if viewer.file.is_some() {
                buttons = buttons.push(action("Abrir en el editor", Msg::EditSource, false, p));
            }
            buttons = buttons.push(action("Copiar ruta", Msg::CopyLink, false, p));
        } else {
            buttons = buttons.push(action("Abrir en claude.ai", Msg::OpenInBrowser, false, p));
            buttons = buttons.push(action("Copiar enlace", Msg::CopyLink, false, p));
        }
        if viewer.file.is_some() {
            buttons = buttons.push(action("Mostrar el archivo", Msg::ShowFolder, false, p));
        }
        buttons = buttons.push(action("Cerrar (Esc)", Msg::Close, false, p));
        let header = column![
            row![
                text(viewer.label.icon).font(SYMBOLS).size(12).color(color(p.text.tertiary)),
                text(viewer.label.name.clone()).font(UI_STRONG).size(ty::HEADING),
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center),
            text(viewer.label.url.clone()).font(MONO).size(ty::MICRO).color(color(p.text.tertiary)),
            row![switch, Space::new().width(Length::Fill), buttons]
                .spacing(12)
                .align_y(iced::Alignment::Center),
        ]
        .spacing(6);
        let mut body = column![header].spacing(10);
        if let Some(notice) = &viewer.notice
            && viewer.mode == Mode::Formatted
        {
            body = body.push(text(notice.clone()).size(ty::SMALL).color(color(p.text.secondary)));
        }
        let note = |line: String| -> Element<'_, Message> {
            text(line)
                .size(ty::BODY)
                .line_height(ty::READ_LINE)
                .color(color(p.text.secondary))
                .into()
        };
        let content: Element<'_, Message> = match (&viewer.file, &viewer.text) {
            (None, _) if viewer.local => note(LOCAL_GONE.to_string()),
            (None, _) if viewer.remote => {
                body = body.push(text(SIGN_IN).size(ty::SMALL).color(color(p.text.tertiary)));
                self.page_place()
            }
            (None, _) => {
                column![note(GONE.to_string()), note("Se ve completa en claude.ai.".to_string()),]
                    .spacing(6)
                    .into()
            }
            (Some(_), None) => note("Leyendo…".into()),
            (Some(_), Some(Err(e))) => note(format!("No pude leer el archivo: {e}")),
            (Some(_), Some(Ok(_))) => match (viewer.mode, viewer.format) {
                (Mode::Formatted, Format::Markdown) => scrollable(
                    container(self.blocks_view(&viewer.session, &viewer.blocks)).padding([4, 12]),
                )
                .height(Length::Fill)
                .into(),
                (Mode::Formatted, _) => self.page_place(),
                (Mode::Code, _) => match &viewer.code {
                    Some(editor) => {
                        hangar_editor::view(editor, true).map(|m| Message::Artifact(Msg::Code(m)))
                    }
                    None => note("Leyendo…".into()),
                },
            },
        };
        let typed_note = viewer.info.typed && viewer.file.is_some();
        if typed_note {
            body = body.push(note(
                "Hecho con una plantilla de claude.ai: sus scripts corren solo allá. Acá se ve la fuente."
                    .into(),
            ));
        }
        body = body.push(container(content).height(Length::Fill).width(Length::Fill));
        Some(body.into())
    }
}
