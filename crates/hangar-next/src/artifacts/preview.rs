//! "Vista previa" of the code view: the open Markdown file drawn formatted, by the renderer the
//! conversation and the artifacts viewer use, beside the source or in its place, as VS Code's
//! Markdown preview does (Ctrl+Shift+V). It follows the edits, unsaved ones included. An HTML
//! file opens in the viewer instead, whose formatted view is the system webview.

use std::path::{Path, PathBuf};

use crate::typography as ty;
use hangar_core::artifacts::{Format, format_of};
use iced::widget::{Space, column, container, row, rule, scrollable, text};
use iced::{Element, Length, Task};

use super::super::shell::fill;
use super::super::{App, Message, UI_STRONG, color};
use super::Msg;
use crate::icons::{self, Icon};

/// Where the preview sits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    /// Beside the source, which stays editable.
    Beside,
    /// In place of the source.
    Instead,
}

/// The preview of one session's code view.
pub struct Preview {
    pub path: PathBuf,
    pub placement: Placement,
    /// The source's version the blocks were made from.
    version: u64,
    pub blocks: Vec<hangar_chat::md::Block>,
}

impl App {
    /// "Vista previa" on `path` in `session`'s code view: Markdown toggles the preview beside
    /// the source; HTML opens the viewer, formatted.
    pub(in crate::app) fn toggle_preview(&mut self, session: &str, path: PathBuf) -> Task<Message> {
        if format_of(&path) == Format::Html {
            return self.open_document(session, &path);
        }
        let same = self.artifacts.previews.get(session).is_some_and(|p| p.path == path);
        if same {
            self.artifacts.previews.remove(session);
            return Task::none();
        }
        let preview =
            Preview { path, placement: Placement::Beside, version: u64::MAX, blocks: Vec::new() };
        self.artifacts.previews.insert(session.to_string(), preview);
        self.refresh_preview(session);
        Task::none()
    }

    /// Makes the preview's blocks again when its file's text changed.
    pub(in crate::app) fn refresh_preview(&mut self, session: &str) {
        let Some(preview) = self.artifacts.previews.get_mut(session) else { return };
        let Some(editor) = self.ides.get(session).and_then(|i| i.editor()) else { return };
        if editor.path() != Some(preview.path.as_path()) {
            return;
        }
        let version = editor.buffer().version();
        if version != preview.version {
            preview.blocks = hangar_chat::md::blocks(&editor.buffer().text());
            preview.version = version;
        }
    }

    pub(in crate::app) fn preview_message(&mut self, message: Msg) {
        match message {
            Msg::PreviewPlace(session, placement) => {
                if let Some(preview) = self.artifacts.previews.get_mut(&session) {
                    preview.placement = placement;
                }
            }
            Msg::PreviewClose(session) => {
                self.artifacts.previews.remove(&session);
            }
            _ => {}
        }
    }

    /// The preview of `session` when its file is the one on screen in the files page.
    fn preview_shown(&self, session: &str) -> Option<&Preview> {
        let preview = self.artifacts.previews.get(session)?;
        let ide = self.ides.get(session)?;
        (ide.page == crate::ide::Page::Files
            && ide.editor().and_then(|e| e.path()) == Some(preview.path.as_path()))
        .then_some(preview)
    }

    /// The code view `base` with the preview of `session` beside it or in its place.
    pub(in crate::app) fn with_preview<'a>(
        &'a self,
        session: &str,
        base: Element<'a, Message>,
    ) -> Element<'a, Message> {
        let Some(preview) = self.preview_shown(session) else { return base };
        let panel = self.preview_panel(session, preview);
        match preview.placement {
            Placement::Instead => panel,
            Placement::Beside => row![
                container(base).width(Length::FillPortion(1)).height(Length::Fill),
                rule::vertical(1),
                container(panel).width(Length::FillPortion(1)).height(Length::Fill),
            ]
            .into(),
        }
    }

    fn preview_panel<'a>(&'a self, session: &str, preview: &'a Preview) -> Element<'a, Message> {
        let p = &self.palette;
        let name = file_name(&preview.path);
        let place = |label: &'a str, placement: Placement| {
            let on = preview.placement == placement;
            super::view::action(label, Msg::PreviewPlace(session.into(), placement), on, p)
        };
        let header = row![
            icons::icon(Icon::FileText, icons::SMALL, color(p.text.secondary)),
            text(format!("Vista previa · {name}"))
                .font(UI_STRONG)
                .size(ty::BODY)
                .wrapping(text::Wrapping::None),
            Space::new().width(Length::Fill),
            place("Al lado", Placement::Beside),
            place("En lugar del código", Placement::Instead),
            super::view::action("Cerrar", Msg::PreviewClose(session.into()), false, p),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center);
        let body = scrollable(
            container(self.blocks_view(session, &preview.blocks))
                .padding([8, 20])
                .width(Length::Fill),
        )
        .height(Length::Fill);
        container(column![container(header).padding([6, 12]), rule::horizontal(1), body])
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| iced::widget::container::Style {
                background: fill(color(p.bg.base)),
                ..Default::default()
            })
            .into()
    }
}

fn file_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}
