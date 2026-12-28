//! The Artifacts view of a session: every artifact it published and every Markdown or HTML
//! document it wrote or linked, each opening the viewer; and the same list in the
//! conversation's right rail.

use crate::typography as ty;
use hangar_core::session_links::{self, Document};
use iced::widget::{Space, button, column, container, row, scrollable, text, tooltip};
use iced::{Border, Element, Length};

use super::super::shell::{fill, hover_tip};
use super::super::{App, Message, UI_STRONG, color};
use super::Msg;
use crate::terminal_view::{MONO, SYMBOLS};
use crate::tokens::Theme as Palette;

/// The Artifacts view's section of the artifacts this session published.
pub const MADE: &str = "Publicados en esta sesión";
/// Its section of the ones the session only named, often published by another session.
pub const NAMED: &str = "Nombrados en la conversación";

/// The first line of the Artifacts view of a session that has none yet.
pub const EMPTY: &str = "Esta sesión todavía no tiene artifacts ni documentos.";
/// How they appear, under [`EMPTY`].
pub const EMPTY_HOW: &str = "Aparecen acá cuando Claude publica un artifact (un enlace claude.ai/artifact/…) \
o escribe o enlaza un archivo Markdown (.md) o HTML (.html). Cada uno se abre formateado, \
con \"Código\" para ver la fuente.";

/// The glyph of an artifact, or of a document.
pub fn glyph(doc: &Document) -> &'static str {
    if doc.artifact { "◆" } else { "▤" }
}

/// When an artifact was published, or its newest version, as a row says it:
/// "publicada 1 dic 14:05", "actualizada 14:05".
pub fn when(doc: &Document) -> Option<String> {
    let (word, at) = match (&doc.published, &doc.updated) {
        (Some(first), Some(newest)) if first != newest => ("actualizada", newest),
        (Some(first), _) => ("publicada", first),
        (None, Some(newest)) => ("actualizada", newest),
        (None, None) => return None,
    };
    crate::chat::clock::turn_time(at).map(|t| format!("{word} {t}"))
}

/// What a row says first under its name: an artifact's kind, a document's file name.
fn first_detail(doc: &Document) -> String {
    match (&doc.file_name, doc.artifact) {
        (Some(name), false) => name.clone(),
        _ => doc.kind.clone(),
    }
}

/// One row: glyph, name with when it was published on the right, and under it its kind or
/// file name and what it is about; a click opens the viewer. The pointer on it shows all of
/// it and where it lives.
pub fn document_row<'a>(session: &str, doc: &Document, p: &'a Palette) -> Element<'a, Message> {
    let mut title = row![
        container(
            text(doc.name.clone())
                .size(ty::BODY)
                .color(color(p.text.primary))
                .wrapping(text::Wrapping::None)
        )
        .width(Length::Fill)
        .clip(true)
    ]
    .spacing(8)
    .align_y(iced::Alignment::Center);
    if let Some(when) = when(doc) {
        title = title.push(
            text(when).size(ty::MICRO).color(color(p.text.tertiary)).wrapping(text::Wrapping::None),
        );
    }
    let faint = |line: String| {
        text(line).size(ty::MICRO).color(color(p.text.tertiary)).wrapping(text::Wrapping::None)
    };
    let mut under = row![faint(first_detail(doc))];
    if let Some(about) = &doc.about {
        under = under.push(faint(" · ".into())).push(
            text(about.clone())
                .size(ty::MICRO)
                .color(color(p.text.secondary))
                .wrapping(text::Wrapping::None),
        );
    }
    let body = row![
        text(glyph(doc)).font(SYMBOLS).size(12).color(color(p.text.tertiary)),
        column![title, container(under).width(Length::Fill).clip(true)]
            .spacing(1)
            .width(Length::Fill),
    ]
    .spacing(10)
    .align_y(iced::Alignment::Center);
    let open = Msg::OpenDocument { session: session.into(), url: doc.url.clone() };
    let line = button(container(body).clip(true))
        .padding([6, 8])
        .width(Length::Fill)
        .on_press(Message::Artifact(open))
        .style(move |_, status| button::Style {
            background: match status {
                button::Status::Hovered => fill(color(p.bg.hover)),
                _ => None,
            },
            text_color: color(p.text.primary),
            border: Border { radius: 5.0.into(), ..Border::default() },
            ..button::Style::default()
        });
    hover_tip(line, document_tip(doc, p), tooltip::Position::Left).into()
}

/// The tooltip of a row: the whole name, what it is about, its kind and when, and where it
/// lives (a document's whole path).
fn document_tip<'a>(doc: &Document, p: &'a Palette) -> Element<'a, Message> {
    let mut lines =
        column![text(doc.name.clone()).size(ty::SMALL).color(color(p.text.primary))].spacing(3);
    if let Some(about) = &doc.about {
        lines = lines.push(
            text(about.clone())
                .size(ty::SMALL)
                .line_height(ty::READ_LINE)
                .color(color(p.text.secondary)),
        );
    }
    let kind = match when(doc) {
        Some(when) => format!("{} · {when}", doc.kind),
        None => doc.kind.clone(),
    };
    let place = match &doc.file {
        Some(file) => file.clone(),
        None => doc.place.clone(),
    };
    lines = lines
        .push(text(kind).size(ty::MICRO).color(color(p.text.tertiary)))
        .push(text(place).font(MONO).size(ty::MICRO).color(color(p.text.tertiary)));
    container(lines)
        .padding([6, 10])
        .max_width(420)
        .style(move |_| container::Style {
            background: fill(color(p.bg.elevated)),
            border: Border { color: color(p.border.default), width: 1.0, radius: 5.0.into() },
            ..container::Style::default()
        })
        .into()
}

impl App {
    /// The artifacts and documents of `session`, newest first.
    pub(in crate::app) fn documents(&self, session: &str) -> Vec<Document> {
        self.card(session)
            .map(|c| session_links::documents(&c.links, &c.link_info))
            .unwrap_or_default()
    }

    /// The Artifacts view of `session`, as a tab of its pane.
    pub(in crate::app) fn documents_page(&self, session: &str) -> Element<'_, Message> {
        let p = &self.palette;
        let docs = self.documents(session);
        let count = match docs.len() {
            0 => String::new(),
            1 => "1 en esta sesión".into(),
            n => format!("{n} en esta sesión"),
        };
        let mut page = column![
            row![
                text("Artifacts y documentos").font(UI_STRONG).size(ty::HEADING),
                text(count).size(ty::SMALL).color(color(p.text.tertiary)),
            ]
            .spacing(10)
            .align_y(iced::Alignment::Center),
        ]
        .spacing(4)
        .width(Length::Fill)
        .max_width(820);
        if docs.is_empty() {
            page = page.push(Space::new().height(12)).push(
                column![
                    text(EMPTY).size(ty::READ).color(color(p.text.primary)),
                    text(EMPTY_HOW)
                        .size(ty::BODY)
                        .line_height(ty::READ_LINE)
                        .color(color(p.text.secondary)),
                ]
                .spacing(6),
            );
        }
        let (artifacts, files): (Vec<&Document>, Vec<&Document>) =
            docs.iter().partition(|d| d.artifact);
        let (made, named): (Vec<&Document>, Vec<&Document>) =
            artifacts.into_iter().partition(|d| d.created);
        for (title, group) in [(MADE, made), (NAMED, named), ("Documentos", files)] {
            if group.is_empty() {
                continue;
            }
            page = page
                .push(Space::new().height(10))
                .push(text(title).font(UI_STRONG).size(ty::SMALL).color(color(p.text.secondary)));
            for doc in group {
                page = page.push(document_row(session, doc, p));
            }
        }
        let body = container(page).padding([16, 24]).width(Length::Fill);
        container(scrollable(container(body).center_x(Length::Fill)).height(Length::Fill))
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| iced::widget::container::Style {
                background: fill(color(p.bg.base)),
                ..Default::default()
            })
            .into()
    }

    /// Ctrl+. a, the activity bar and the header's button: the focused session's Artifacts
    /// tab, opened and on screen.
    pub(in crate::app) fn show_documents(&mut self) -> iced::Task<Message> {
        let Some(id) = self.focused().map(String::from) else {
            self.set_notice("Abrí una sesión para ver sus artifacts");
            return iced::Task::none();
        };
        self.artifacts.shown = false;
        self.set_view(&id, super::super::panes::View::Artifacts)
    }
}
