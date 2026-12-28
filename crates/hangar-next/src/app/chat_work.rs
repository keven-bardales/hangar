//! What a session's work produced, as cards at the end of its conversation: the captures its
//! agent saved, and its pull request or the lines its branch changed. A click opens the
//! captures in the viewer, or the review of the branch.

use hangar_core::evidence;
use iced::widget::{Space, button, column, container, image, row, text};
use iced::{Element, Length, Task};
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::chat::ChatMsg;
use super::media::Pic;
use super::shell::fill;
use super::{App, Message, UI_MEDIUM, background, color, later};
use crate::icons::{self, Icon};
use crate::{context, controls, typography as ty};

/// One card and the space above it. Fixed, so the list knows how tall the cards are without
/// measuring them.
const CARD: f32 = 72.0;
const GAP: f32 = 8.0;
const SHOT: (u32, u32) = (96, 56);
/// How far back the transcript is read for the files it names.
const TURNS: usize = 2_000;
/// Between two readings of one session.
const EVERY_MS: u64 = 20_000;

/// The cards' facts, read off the window's thread.
#[derive(Clone, Debug, Default)]
pub struct Work {
    pub pictures: Vec<PathBuf>,
    pub videos: Vec<PathBuf>,
    /// The newest picture, small.
    pub shot: Option<image::Handle>,
    /// Files, lines added and lines removed against the default branch.
    pub changed: (usize, usize, usize),
    pub pull_request: bool,
}

/// When a session's work was read, and what it was.
#[derive(Debug, Default)]
pub struct Reading {
    pub work: Work,
    at_ms: u64,
    busy: bool,
    /// Another reading is coming for what changed since the last one.
    due: bool,
}

impl Work {
    fn captures(&self) -> bool {
        !self.pictures.is_empty() || !self.videos.is_empty()
    }

    fn change(&self) -> bool {
        self.pull_request || self.changed.0 > 0
    }

    /// The height of the cards under the turns.
    pub fn height(&self) -> f32 {
        let cards = u8::from(self.captures()) + u8::from(self.change());
        f32::from(cards) * (CARD + GAP)
    }
}

/// `3 capturas y 1 video`.
fn captures_line(pictures: usize, videos: usize) -> String {
    let count = |n: usize, one: &str| match n {
        0 => None,
        1 => Some(format!("1 {one}")),
        n => Some(format!("{n} {one}s")),
    };
    let parts = [count(pictures, "captura"), count(videos, "video")];
    parts.into_iter().flatten().collect::<Vec<_>>().join(" y ")
}

fn read(transcript: Option<&Path>, folder: &Path) -> Work {
    let turns = transcript.and_then(|path| hangar_core::chat::read(path, TURNS).ok());
    let mut work = Work::default();
    for file in evidence::files(&turns.unwrap_or_default(), folder) {
        match file.kind {
            "image" => work.pictures.push(file.path),
            "video" => work.videos.push(file.path),
            _ => {}
        }
    }
    work.shot = work.pictures.first().and_then(|path| small(path));
    work.changed = hangar_core::vcs::branch_total(folder).unwrap_or_default();
    work
}

/// The picture at twice the size it is drawn, cut to its shape.
pub(super) fn small(path: &Path) -> Option<image::Handle> {
    let whole = ::image::open(path).ok()?;
    let (width, height) = (SHOT.0 * 2, SHOT.1 * 2);
    let cut = whole.resize_to_fill(width, height, ::image::imageops::FilterType::Triangle);
    Some(image::Handle::from_rgba(width, height, cut.into_rgba8().into_raw()))
}

impl App {
    /// Reads what the session's work produced, at most once every [`EVERY_MS`]; news in
    /// between is read when that time is over.
    pub(super) fn chat_read_work(&mut self, id: &str) -> Task<Message> {
        let Some(folder) = self.session(id).map(|s| s.folder.clone()) else {
            return Task::none();
        };
        let transcript = self.local.sessions.get(id).and_then(|e| e.transcript.clone());
        let Some(chat) = self.chats.get_mut(id) else { return Task::none() };
        let reading = &mut chat.work;
        let left = (reading.at_ms + EVERY_MS).saturating_sub(hangar_core::ids::now_ms());
        if reading.busy || left > 0 {
            if std::mem::replace(&mut reading.due, true) {
                return Task::none();
            }
            let wait = Duration::from_millis(left.max(1_000));
            return later(wait, Message::Chat(ChatMsg::WorkDue(id.to_string())));
        }
        reading.busy = true;
        let id = id.to_string();
        background(move || {
            Message::Chat(ChatMsg::WorkRead(id, Box::new(read(transcript.as_deref(), &folder))))
        })
    }

    pub(super) fn chat_work_due(&mut self, id: &str) -> Task<Message> {
        let Some(chat) = self.chats.get_mut(id) else { return Task::none() };
        chat.work.due = false;
        // Nobody looks at it: opening it, or its next news, reads it again.
        if !chat.on || self.minimized {
            return Task::none();
        }
        self.chat_read_work(id)
    }

    pub(super) fn chat_work_read(&mut self, id: &str, mut work: Work) {
        work.pull_request = self.details.get(id).is_some_and(|d| d.pr.is_some());
        if let Some(chat) = self.chats.get_mut(id) {
            chat.work.busy = false;
            chat.work.at_ms = hangar_core::ids::now_ms();
            chat.work.work = work;
        }
    }

    /// The cards, for the end of the conversation.
    pub(super) fn work_view<'a>(&'a self, id: &str, work: &'a Work) -> Element<'a, Message> {
        let p = &self.palette;
        let mut cards = column![].width(Length::Fill);
        if work.captures() {
            let title = captures_line(work.pictures.len(), work.videos.len());
            let newest = work.pictures.first().or(work.videos.first());
            let name = newest.and_then(|path| path.file_name()).map(|n| n.to_string_lossy());
            let shot: Element<'a, Message> = match &work.shot {
                Some(handle) => image(handle.clone())
                    .width(SHOT.0 as f32)
                    .height(SHOT.1 as f32)
                    .border_radius(6.0)
                    .into(),
                None => container(icons::icon(Icon::Play, icons::SIZE, color(p.text.secondary)))
                    .center_x(SHOT.0 as f32)
                    .center_y(SHOT.1 as f32)
                    .into(),
            };
            let open = match (work.pictures.is_empty(), work.videos.first()) {
                (true, Some(video)) => ChatMsg::OpenFile(video.clone()),
                _ => {
                    let pics = work.pictures.iter().cloned().map(Pic::File).collect();
                    ChatMsg::Gallery(id.to_string(), pics, 0)
                }
            };
            let words = column![
                text(title).font(UI_MEDIUM).size(ty::BODY).color(color(p.text.primary)),
                line(name.unwrap_or_default().into_owned(), color(p.text.secondary)),
            ];
            cards = cards.push(self.work_card(
                row![shot, words.spacing(3)].spacing(12).align_y(iced::Alignment::Center).into(),
                Message::Chat(open),
            ));
        }
        if work.change() {
            let pr = self.details.get(id).and_then(|d| d.pr.as_ref()).map(context::pr_view);
            let (files, added, removed) = work.changed;
            let count = format!("{files} {}", if files == 1 { "archivo" } else { "archivos" });
            let title = match &pr {
                Some(pr) => format!("Pull request {} · {}", pr.number, pr.state),
                None => format!("{count} con cambios"),
            };
            let mut facts = row![].spacing(8);
            if files > 0 {
                facts = facts
                    .push(line(format!("+{added}"), color(p.state.working)))
                    .push(line(format!("−{removed}"), color(p.status.danger)));
            }
            let mut words =
                column![text(title).font(UI_MEDIUM).size(ty::BODY).color(color(p.text.primary))]
                    .spacing(3);
            if let Some(pr) = pr {
                let tint = if pr.ci == Some(false) { p.status.danger } else { p.text.secondary };
                let said = match files {
                    0 => pr.checks,
                    _ => format!("en {count}, {}", pr.checks),
                };
                facts = facts.push(line(said, color(tint)));
                words = words.push(line(pr.title, color(p.text.secondary)));
            }
            let icon = icons::icon(Icon::PullRequest, icons::SIZE, color(p.text.secondary));
            let icon = container(icon).center_x(28).center_y(Length::Fill);
            cards = cards.push(self.work_card(
                row![icon, words.push(facts)].spacing(8).into(),
                Message::PrChanges(id.to_string()),
            ));
        }
        cards.into()
    }

    fn work_card<'a>(
        &'a self,
        inside: Element<'a, Message>,
        open: Message,
    ) -> Element<'a, Message> {
        let p = &self.palette;
        let chevron = icons::icon(Icon::ChevronRight, icons::SIZE, color(p.text.tertiary));
        let inside = row![container(inside).width(Length::Fill).clip(true), chevron]
            .spacing(10)
            .align_y(iced::Alignment::Center);
        let card = button(container(inside).center_y(Length::Fill))
            .padding([6, 10])
            .width(Length::Fill)
            .height(CARD)
            .on_press(open)
            .style(move |_, status| {
                let mut style = controls::secondary(p, status);
                style.border.radius = 10.0.into();
                if status == button::Status::Active {
                    style.background = fill(color(p.bg.panel));
                }
                style
            });
        column![Space::new().height(GAP), card].into()
    }
}

/// A line that never wraps, so a card keeps its height.
fn line<'a>(said: String, tint: iced::Color) -> iced::widget::Text<'a> {
    text(said).size(ty::SMALL).color(tint).wrapping(text::Wrapping::None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_captures_are_counted_in_words() {
        assert_eq!(captures_line(3, 1), "3 capturas y 1 video");
        assert_eq!(captures_line(1, 0), "1 captura");
        assert_eq!(captures_line(0, 2), "2 videos");
    }

    #[test]
    fn each_card_adds_its_height_and_none_adds_nothing() {
        let mut work = Work::default();
        assert_eq!(work.height(), 0.0);
        work.pull_request = true;
        assert_eq!(work.height(), CARD + GAP);
        work.videos.push("demo.mp4".into());
        assert_eq!(work.height(), 2.0 * (CARD + GAP));
    }

    #[test]
    fn the_newest_picture_is_made_small() {
        let path = std::env::temp_dir().join(format!("hangar-work-{}.png", std::process::id()));
        ::image::RgbaImage::new(1200, 900).save(&path).unwrap();
        let handle = small(&path);
        std::fs::remove_file(&path).unwrap();
        assert!(matches!(handle, Some(image::Handle::Rgba { width: 192, height: 112, .. })));
        assert!(small(Path::new("/no/such.png")).is_none());
    }
}
