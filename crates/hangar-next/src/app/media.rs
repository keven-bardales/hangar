//! The media panel of chat mode: every picture, screenshot group, document, video and path a
//! conversation shared, newest first, beside the turns. Pictures open in the viewer, where
//! Left and Right (or Space) walk through the group and Esc closes; videos open in the
//! system's player, since an embedded one needs GStreamer installed on Windows; documents
//! open in the code view, or the system's program for formats it cannot show.

use hangar_chat::media::{Shared, What, picture_groups};
use iced::widget::{Space, button, column, container, image, row, scrollable, sensor, text};
use iced::{Element, Length, Task};
use std::path::{Path, PathBuf};

use super::chat::{ChatMsg, ChatSession, ImageKey, Picture};
use super::shell::{fill, hover_tip, icon_flat, tip_box, tip_box_owned};
use super::{App, Message, UI_MEDIUM, UI_STRONG, background, color};
use crate::chat::{clock, media};
use crate::icons::{self, Icon};

/// The panel's width beside the turns.
const PANEL_WIDTH: f32 = 300.0;
/// Thumbnails drawn per group before "+N".
const GROUP_SHOWN: usize = 8;
/// Formats the code view cannot show, opened with the system's program instead.
const OUTSIDE: [&str; 9] = ["pdf", "docx", "xlsx", "pptx", "zip", "doc", "xls", "odt", "key"];

/// A picture the viewer can show: inside a transcript line, or a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pic {
    Embedded(ImageKey),
    File(PathBuf),
}

impl App {
    /// The media button: opens or closes the panel, reading the transcript the first time.
    pub(super) fn toggle_media(&mut self, id: &str) -> Task<Message> {
        let transcript = self.local.sessions.get(id).and_then(|e| e.transcript.clone());
        let cwd = self.session(id).map(|s| s.folder.clone()).unwrap_or_default();
        let Some(chat) = self.chats.get_mut(id) else { return Task::none() };
        chat.media_open = !chat.media_open;
        if !chat.media_open || chat.media.is_some() {
            return Task::none();
        }
        let Some(transcript) = transcript else {
            chat.media = Some(Vec::new());
            return Task::none();
        };
        let id = id.to_string();
        background(move || {
            let shared = std::fs::read_to_string(&transcript)
                .map(|text| {
                    let conversation = hangar_chat::Conversation::parse(&text);
                    hangar_chat::media::shared(&conversation, &cwd)
                })
                .unwrap_or_default();
            Message::Chat(ChatMsg::MediaRead(id, shared))
        })
    }

    /// Opens the viewer on picture `at` of `pics`, loading it first when it is still inside
    /// the transcript.
    pub(super) fn show_picture(&mut self, id: &str, pics: Vec<Pic>, at: usize) -> Task<Message> {
        let Some(pic) = pics.get(at).cloned() else { return Task::none() };
        let ready = match &pic {
            Pic::File(path) => Some(image::Handle::from_path(path)),
            Pic::Embedded(key) => match self.chat_pictures.get(key) {
                Some(Picture::Ready(handle)) => Some(handle.clone()),
                _ => None,
            },
        };
        let Some(chat) = self.chats.get_mut(id) else { return Task::none() };
        chat.gallery = pics;
        chat.gallery_at = Some(at);
        chat.gallery_wait = None;
        if let Some(handle) = ready {
            self.chat_viewer = Some(handle);
            return Task::none();
        }
        let Pic::Embedded(key) = pic else { return Task::none() };
        chat.gallery_wait = Some(key.clone());
        self.chat_message(ChatMsg::LoadImage(key))
    }

    /// Left (-1), Right or Space (+1) in the viewer: the picture before or after, wrapping.
    pub(super) fn gallery_step(&mut self, step: i32) -> Task<Message> {
        let Some(id) = self.focused().map(String::from) else { return Task::none() };
        let Some(chat) = self.chats.get(&id) else { return Task::none() };
        let (Some(at), len) = (chat.gallery_at, chat.gallery.len()) else {
            return Task::none();
        };
        if len == 0 {
            return Task::none();
        }
        let next = (at as i64 + step as i64).rem_euclid(len as i64) as usize;
        let pics = chat.gallery.clone();
        self.show_picture(&id, pics, next)
    }

    /// A file a message named, where it really is: as written, or under a folder the same
    /// message names. `None`, with a notice, when it is nowhere: Windows would answer a
    /// missing file with a dialog of its own.
    fn find_named(&mut self, id: &str, path: PathBuf) -> Option<PathBuf> {
        // Looking at a share on another machine hands it the user's Windows credentials.
        if hangar_core::links::remote(&path) {
            self.set_notice(format!(
                "Hangar no abre archivos de otra computadora: {}",
                path.display()
            ));
            return None;
        }
        if path.exists() {
            return Some(path);
        }
        let cwd = self.session(id).map(|s| s.folder.clone()).unwrap_or_default();
        let written = path.strip_prefix(&cwd).unwrap_or(&path).to_string_lossy().into_owned();
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let said = self
            .chats
            .get(id)
            .and_then(|c| c.thread().turns.iter().rev().find(|v| v.turn.text.contains(&name)))
            .map(|v| v.turn.text.clone())
            .unwrap_or_default();
        let found = media::resolve_existing(&written, &cwd, &said);
        if found.is_none() {
            self.set_notice(format!("No encontré {name}: no está en {}", cwd.display()));
        }
        found
    }

    /// A document, video or path of the panel: videos and office files outside, the rest in
    /// the code view.
    pub(super) fn open_shared(&mut self, id: &str, path: PathBuf) -> Task<Message> {
        let Some(path) = self.find_named(id, path) else { return Task::none() };
        let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase());
        let outside = media::kind(&path) == media::Kind::Video
            || ext.as_deref().is_some_and(|e| OUTSIDE.contains(&e))
            || path.is_dir();
        if outside {
            return self.chat_message(ChatMsg::OpenFile(path));
        }
        self.chat_message(ChatMsg::OpenAt(id.to_string(), path, None, None))
    }

    /// The panel, beside the turns.
    pub(super) fn media_panel<'a>(
        &'a self,
        id: &str,
        chat: &'a ChatSession,
        transcript: Option<&Path>,
    ) -> Element<'a, Message> {
        let p = &self.palette;
        let close =
            icon_flat(Icon::Close, Some(Message::Chat(ChatMsg::ToggleMedia(id.to_string()))), p);
        let count = chat.media.as_ref().map(Vec::len).unwrap_or_default();
        let head = row![
            text("Medios").font(UI_STRONG).size(13),
            text(count.to_string()).size(11).color(color(p.text.tertiary)),
            Space::new().width(Length::Fill),
            hover_tip(
                close,
                tip_box("Cerrar los medios", p),
                iced::widget::tooltip::Position::Left
            ),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center);
        let mut body = column![head].spacing(10);
        match &chat.media {
            None => body = body.push(note("Leyendo la conversación…", p)),
            Some(shared) if shared.is_empty() => {
                body = body.push(note("Esta conversación no compartió imágenes ni archivos", p));
            }
            Some(shared) => {
                body = body.push(self.groups_view(id, shared, transcript));
                for (title, kind) in [
                    ("Videos", Section::Videos),
                    ("Documentos", Section::Documents),
                    ("Rutas", Section::Paths),
                ] {
                    let rows: Vec<&Shared> =
                        shared.iter().rev().filter(|s| section(s) == Some(kind)).collect();
                    if rows.is_empty() {
                        continue;
                    }
                    body = body.push(text(title).font(UI_MEDIUM).size(12));
                    for item in rows {
                        body = body.push(self.file_row(id, item, kind));
                    }
                }
            }
        }
        container(scrollable(body.padding([10, 12])).height(Length::Fill))
            .width(PANEL_WIDTH)
            .height(Length::Fill)
            .style(move |_| container::Style {
                background: fill(color(p.bg.panel)),
                ..container::Style::default()
            })
            .into()
    }

    /// The screenshot groups, newest first, each with its time and "Ir al mensaje".
    fn groups_view<'a>(
        &'a self,
        id: &str,
        shared: &'a [Shared],
        transcript: Option<&Path>,
    ) -> Element<'a, Message> {
        let p = &self.palette;
        let groups = picture_groups(shared);
        let mut out = column![].spacing(10);
        if groups.is_empty() {
            return out.into();
        }
        out = out.push(text("Capturas").font(UI_MEDIUM).size(12));
        for group in groups.iter().rev() {
            let pics: Vec<Pic> =
                group.iter().filter_map(|at| pic_of(&shared[*at], transcript)).collect();
            let Some(first) = group.first().map(|at| &shared[*at]) else { continue };
            let when = clock::turn_time(&first.at).unwrap_or_default();
            let label = match pics.len() {
                1 => format!("{when} · 1 imagen"),
                n => format!("{when} · {n} imágenes"),
            };
            let jump = Message::Chat(ChatMsg::JumpTo(id.to_string(), first.turn));
            let caption = row![
                text(label).size(11).color(color(p.text.secondary)),
                Space::new().width(Length::Fill),
                button(text("Ir al mensaje").size(11).color(color(p.accent.default)))
                    .padding([0, 4])
                    .on_press(jump)
                    .style(|_, _| button::Style::default()),
            ]
            .align_y(iced::Alignment::Center);
            let mut thumbs = row![].spacing(6);
            for (n, pic) in pics.iter().enumerate().take(GROUP_SHOWN) {
                thumbs = thumbs.push(self.media_thumb(id, &pics, n, pic));
            }
            if pics.len() > GROUP_SHOWN {
                let more = format!("+{}", pics.len() - GROUP_SHOWN);
                thumbs = thumbs.push(text(more).size(12).color(color(p.text.tertiary)));
            }
            out = out.push(column![caption, thumbs.wrap()].spacing(4));
        }
        out.into()
    }

    /// One thumbnail of a group, 80 px, loaded when it comes near the screen.
    fn media_thumb<'a>(
        &'a self,
        id: &str,
        pics: &[Pic],
        at: usize,
        pic: &Pic,
    ) -> Element<'a, Message> {
        let p = &self.palette;
        let open = Message::Chat(ChatMsg::Gallery(id.to_string(), pics.to_vec(), at));
        let handle = match pic {
            Pic::File(path) => Some(image::Handle::from_path(path)),
            Pic::Embedded(key) => match self.chat_pictures.get(key) {
                Some(Picture::Ready(handle)) => Some(handle.clone()),
                _ => None,
            },
        };
        let shown: Element<'a, Message> = match (handle, pic) {
            (Some(handle), _) => image(handle).width(80).height(60).into(),
            (None, Pic::Embedded(key)) => {
                let load = key.clone();
                let box_ = container(text("imagen…").size(10).color(color(p.text.tertiary)))
                    .center_x(80)
                    .center_y(60);
                sensor(box_)
                    .key(key.clone())
                    .on_show(move |_| Message::Chat(ChatMsg::LoadImage(load.clone())))
                    .into()
            }
            (None, Pic::File(_)) => Space::new().width(80).height(60).into(),
        };
        button(shown).padding(0).on_press(open).style(|_, _| button::Style::default()).into()
    }

    /// A document, video or path: its name, its folder under it, opening on a click.
    fn file_row<'a>(&'a self, id: &str, item: &'a Shared, kind: Section) -> Element<'a, Message> {
        let p = &self.palette;
        let What::File(path) = &item.what else { return Space::new().into() };
        let glyph = match kind {
            Section::Videos => Icon::Play,
            Section::Documents => Icon::FileText,
            Section::Paths => Icon::Folder,
        };
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
        let name = name.unwrap_or_else(|| path.display().to_string());
        let open = Message::Chat(ChatMsg::OpenShared(id.to_string(), path.clone()));
        let line = button(
            row![
                icons::icon(glyph, icons::SMALL, color(p.text.secondary)),
                text(name).size(12).wrapping(text::Wrapping::None)
            ]
            .spacing(6)
            .align_y(iced::Alignment::Center),
        )
        .padding([3, 6])
        .width(Length::Fill)
        .on_press(open)
        .style(move |_, status| button::Style {
            background: matches!(status, button::Status::Hovered)
                .then(|| iced::Background::Color(color(p.bg.selected))),
            text_color: color(p.text.primary),
            ..button::Style::default()
        });
        let tip = match kind {
            Section::Videos => {
                format!("{} · se abre en el reproductor del sistema", path.display())
            }
            _ => path.display().to_string(),
        };
        hover_tip(line, tip_box_owned(tip, p), iced::widget::tooltip::Position::Left).into()
    }
}

/// Which list of the panel a shared file goes in; pictures go in the groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Videos,
    Documents,
    Paths,
}

pub fn section(item: &Shared) -> Option<Section> {
    if item.picture() {
        return None;
    }
    let What::File(path) = &item.what else { return None };
    if media::kind(path) == media::Kind::Video {
        return Some(Section::Videos);
    }
    // A name with a suffix is a document; anything else (`src/`, `./run`) a path.
    let named = path.extension().is_some() && !path.to_string_lossy().ends_with('/');
    Some(if named { Section::Documents } else { Section::Paths })
}

/// What the viewer shows for a shared picture.
pub fn pic_of(item: &Shared, transcript: Option<&Path>) -> Option<Pic> {
    match &item.what {
        What::Embedded { line, nth, encoded_len } => {
            Some(Pic::Embedded((transcript?.to_path_buf(), *line, *nth, *encoded_len)))
        }
        What::File(path) => Some(Pic::File(path.clone())),
    }
}

fn note<'a>(said: &'a str, p: &'a crate::tokens::Theme) -> Element<'a, Message> {
    text(said).size(12).color(color(p.text.tertiary)).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use hangar_chat::media::What;

    #[test]
    fn a_shared_file_goes_in_the_list_its_kind_says() {
        let file =
            |path: &str| Shared { turn: 1, at: String::new(), what: What::File(path.into()) };
        assert_eq!(section(&file("/w/demo.mp4")), Some(Section::Videos));
        assert_eq!(section(&file("/w/docs/plan.md")), Some(Section::Documents));
        assert_eq!(section(&file("/w/src/")), Some(Section::Paths));
        assert_eq!(section(&file("/w/shot.png")), None, "pictures go in the groups");
        let embedded = Shared {
            turn: 1,
            at: String::new(),
            what: What::Embedded { line: 4, nth: 1, encoded_len: 9 },
        };
        assert_eq!(
            pic_of(&embedded, Some(Path::new("s.jsonl"))),
            Some(Pic::Embedded((PathBuf::from("s.jsonl"), 4, 1, 9)))
        );
    }
}
