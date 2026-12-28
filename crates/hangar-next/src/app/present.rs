//! `hangar present`: a presentation an agent puts over the whole window, one slide at a time.
//! Pictures are read on a worker thread for the slide on screen and the next one; Markdown and
//! `hangar` components draw with the chat's own renderer; a video, a PDF, an HTML page or a
//! claude.ai page shows in a webview laid over the slide's place, as the artifact viewer does,
//! and opens in its own program where the window cannot hold one.

use std::collections::HashMap;
use std::path::PathBuf;

use hangar_chat::md::Block;
use hangar_core::present::{Body, Deck, Slide, embeddable, label};
use iced::widget::{
    button, canvas, column, container, image, mouse_area, opaque, row, scrollable, stack, text,
};
use iced::{Element, Length, Task};

use super::artifacts::{Page, login_folder, web};
use super::shell::fill;
use super::{App, Message, UI_STRONG, background, color};
use crate::controls::{ghost, secondary};
use crate::typography as ty;

/// How many slides ahead of the one on screen get their pictures read.
const READ_AHEAD: usize = 1;

/// Tallest the explanation under a slide grows before it scrolls.
const NOTE_HEIGHT: f32 = 180.0;

/// How the width splits between the slides and the chat beside them.
const SLIDES_PORTION: u16 = 3;
const CHAT_PORTION: u16 = 2;

#[derive(Clone, Debug)]
pub enum PresentMsg {
    Step(i32),
    Go(usize),
    Close,
    Zoom,
    Picture(PathBuf, Option<image::Handle>),
    /// The window's handle, to lay the slide's page in it.
    Host(Option<isize>),
    /// The slide's file or address in its own program, or the browser.
    OpenApart,
    /// The presenting session's chat beside the slides, or gone.
    ToggleChat,
    /// "Comentar": the chat opens beside the slides with the slide named in its box.
    Comment,
}

pub(super) enum Picture {
    Loading,
    Ready(image::Handle),
    Missing,
}

/// A slide with its Markdown already split into blocks, so the view only draws.
pub(super) struct Shown {
    pub slide: Slide,
    pub blocks: Vec<Block>,
    pub note: Vec<Block>,
}

impl Shown {
    fn new(slide: Slide) -> Shown {
        let blocks = match &slide.body {
            Body::Markdown(text) => hangar_chat::md::blocks(text),
            Body::Component(json) => hangar_chat::md::blocks(&format!("```hangar\n{json}\n```")),
            _ => Vec::new(),
        };
        let note = slide.note.as_deref().map(hangar_chat::md::blocks).unwrap_or_default();
        Shown { slide, blocks, note }
    }

    /// What the strip calls it: its title, else what it is.
    fn name(&self) -> String {
        self.slide.title.clone().unwrap_or_else(|| label(&self.slide.body).to_string())
    }
}

/// The name of the slide on screen, for the line "Comentar" writes.
fn slide_name(shown: &Presentation) -> String {
    shown.current().map(Shown::name).unwrap_or_default()
}

pub(super) struct Presentation {
    /// The session that showed it: its folder and account, and its name in the header.
    pub session: Option<String>,
    pub title: String,
    pub slides: Vec<Shown>,
    pub at: usize,
    pub zoomed: bool,
    pub pictures: HashMap<PathBuf, Picture>,
}

impl Presentation {
    pub fn current(&self) -> Option<&Shown> {
        self.slides.get(self.at)
    }
}

/// The pictures a slide shows.
fn pictures_of(body: &Body) -> Vec<PathBuf> {
    match body {
        Body::Image(path) => vec![path.clone()],
        Body::Grid(paths) => paths.clone(),
        _ => Vec::new(),
    }
}

/// The file a slide's page or program shows, when it is one.
fn file_of(body: &Body) -> Option<&PathBuf> {
    match body {
        Body::Video(path) | Body::Pdf(path) | Body::Html(path) => Some(path),
        _ => None,
    }
}

impl App {
    /// `hangar present`'s request: a new presentation, or slides added to the one on screen,
    /// and the slide to show. Answers what is on screen, or why nothing changed.
    pub(super) fn present(
        &mut self,
        caller: Option<String>,
        deck: Deck,
        add: bool,
        at: Option<usize>,
    ) -> (Task<Message>, Result<String, String>) {
        let session = caller.filter(|c| self.session(c).is_some());
        let first_new = match (&mut self.presentation, add) {
            (Some(shown), true) => {
                let first = shown.slides.len();
                shown.slides.extend(deck.slides.into_iter().map(Shown::new));
                if !deck.title.is_empty() {
                    shown.title = deck.title;
                }
                (first < shown.slides.len()).then_some(first)
            }
            (None, true) if deck.slides.is_empty() => {
                return (Task::none(), Err("no hay ninguna presentación en pantalla".into()));
            }
            _ if deck.slides.is_empty() => {
                return (Task::none(), Err("la presentación no tiene diapositivas".into()));
            }
            _ => {
                self.presentation = Some(Presentation {
                    session,
                    title: deck.title,
                    slides: deck.slides.into_iter().map(Shown::new).collect(),
                    at: 0,
                    zoomed: false,
                    pictures: HashMap::new(),
                });
                Some(0)
            }
        };
        let Some(shown) = self.presentation.as_mut() else {
            return (Task::none(), Err("no hay ninguna presentación en pantalla".into()));
        };
        let target = at.or(first_new).unwrap_or(shown.at);
        if target >= shown.slides.len() {
            let message = format!("la presentación tiene {} diapositivas", shown.slides.len());
            return (Task::none(), Err(message));
        }
        shown.at = target;
        shown.zoomed = false;
        let said = format!("en pantalla: diapositiva {} de {}", target + 1, shown.slides.len());
        // A picture viewer opened from the chat would cover it.
        self.chat_viewer = None;
        let restore = iced::window::latest().and_then(|w| iced::window::minimize(w, false));
        (Task::batch([self.present_moved(), restore]), Ok(said))
    }

    pub(super) fn present_message(&mut self, message: PresentMsg) -> Task<Message> {
        let Some(shown) = self.presentation.as_mut() else { return Task::none() };
        match message {
            PresentMsg::Step(by) => {
                let last = shown.slides.len().saturating_sub(1) as i64;
                let next = (shown.at as i64 + i64::from(by)).clamp(0, last) as usize;
                if next == shown.at {
                    return Task::none();
                }
                shown.at = next;
                shown.zoomed = false;
                self.present_moved()
            }
            PresentMsg::Go(n) if n < shown.slides.len() => {
                shown.at = n;
                shown.zoomed = false;
                self.present_moved()
            }
            PresentMsg::Go(_) => Task::none(),
            PresentMsg::Close => {
                self.presentation = None;
                self.present_web.clear();
                Task::none()
            }
            PresentMsg::Zoom => {
                shown.zoomed = !shown.zoomed;
                Task::none()
            }
            PresentMsg::Picture(path, handle) => {
                let picture = handle.map_or(Picture::Missing, Picture::Ready);
                shown.pictures.insert(path, picture);
                Task::none()
            }
            PresentMsg::Host(parent) => self.present_host(parent),
            PresentMsg::ToggleChat => {
                self.present_chat = !self.present_chat;
                match self.present_chat {
                    true => self.present_chat_open(),
                    false => Task::none(),
                }
            }
            PresentMsg::Comment => {
                let line = format!("Diapositiva {} «{}»: ", shown.at + 1, slide_name(shown));
                self.present_chat = true;
                let open = self.present_chat_open();
                if let Some(id) = self.present_chat_session() {
                    self.add_to_box(&id, &line);
                }
                open
            }
            PresentMsg::OpenApart => {
                let Some(body) = shown.current().map(|s| s.slide.body.clone()) else {
                    return Task::none();
                };
                match body {
                    Body::Url(url) => Task::done(Message::OpenUrl(url)),
                    body => {
                        let Some(path) = file_of(&body).cloned() else { return Task::none() };
                        background(move || match crate::chat::media::open_with_system(&path) {
                            Ok(()) => Message::Ignore,
                            Err(e) => {
                                Message::Notice(Some(crate::chat::media::open_failure(&path, &e)))
                            }
                        })
                    }
                }
            }
        }
    }

    /// The session whose chat goes beside the slides: the one that presented, else the one
    /// in focus.
    pub(super) fn present_chat_session(&self) -> Option<String> {
        let shown = self.presentation.as_ref()?;
        shown.session.clone().or_else(|| self.focused().map(String::from))
    }

    /// The session whose chat is beside the slides now, if any.
    pub(super) fn present_chat_of(&self) -> Option<&str> {
        let shown = self.presentation.as_ref()?;
        if !self.present_chat {
            return None;
        }
        shown.session.as_deref().or_else(|| self.focused())
    }

    /// Reads the chat that goes beside the slides and puts the keys in its box.
    fn present_chat_open(&mut self) -> Task<Message> {
        let Some(id) = self.present_chat_session() else {
            self.present_chat = false;
            self.set_notice("No hay una sesión para abrir su chat al lado");
            return Task::none();
        };
        let ready = if self.chat_on(&id) { Task::none() } else { self.chat_ready(&id) };
        Task::batch([ready, iced::widget::operation::focus(super::chat::box_id(&id))])
    }

    /// The slide on screen changed: read its pictures and the next slide's, and lay its page.
    fn present_moved(&mut self) -> Task<Message> {
        let Some(shown) = self.presentation.as_mut() else { return Task::none() };
        let mut tasks = Vec::new();
        let ahead = shown.slides.iter().skip(shown.at).take(1 + READ_AHEAD);
        let wanted: Vec<PathBuf> = ahead.flat_map(|s| pictures_of(&s.slide.body)).collect();
        for path in wanted {
            if shown.pictures.contains_key(&path) {
                continue;
            }
            shown.pictures.insert(path.clone(), Picture::Loading);
            tasks.push(background(move || {
                match crate::chat::components::read_picture(path.clone()) {
                    crate::chat::components::Msg::Read(path, handle) => {
                        Message::Present(PresentMsg::Picture(path, handle))
                    }
                    _ => Message::Present(PresentMsg::Picture(path, None)),
                }
            }));
        }
        match self.present_page() {
            Some(page) if web::INSIDE => {
                if !self.present_web.has(&page) {
                    self.present_web.clear();
                    tasks.push(
                        iced::window::latest()
                            .and_then(|id| iced::window::run(id, web::parent_handle))
                            .map(|parent| Message::Present(PresentMsg::Host(parent))),
                    );
                }
            }
            _ => self.present_web.clear(),
        }
        Task::batch(tasks)
    }

    /// The page the slide on screen shows in a webview, when it is one.
    fn present_page(&self) -> Option<Page> {
        let shown = self.presentation.as_ref()?;
        let body = &shown.current()?.slide.body;
        if let Some(path) = file_of(body) {
            return Some(Page::File(path.clone()));
        }
        match body {
            Body::Url(url) if embeddable(url) => {
                let account = shown.session.as_deref().and_then(|s| self.session_account(s));
                Some(Page::Url { url: url.clone(), login: login_folder(account.as_deref()) })
            }
            _ => None,
        }
    }

    /// Lays the slide's page in the window `parent`; when it cannot start there, the page
    /// opens in its own program.
    fn present_host(&mut self, parent: Option<isize>) -> Task<Message> {
        let Some(page) = self.present_page() else { return Task::none() };
        if self.present_web.has(&page) {
            return Task::none();
        }
        let Some(parent) = parent else {
            return self.present_message(PresentMsg::OpenApart);
        };
        #[cfg(windows)]
        if let Err(e) = self.present_web.build(parent, &page, hangar_core::config::state_dir()) {
            eprintln!("hangar-next: la diapositiva no se pudo mostrar adentro: {e}");
            return self.present_message(PresentMsg::OpenApart);
        }
        #[cfg(not(windows))]
        let _ = parent;
        Task::none()
    }

    /// The keys a presentation takes while it is on screen and no box is open over it.
    pub(super) fn present_key(&mut self, stroke: crate::keymap::Stroke) -> Option<Task<Message>> {
        use crate::keymap::KeyName;
        let shown = self.presentation.as_ref()?;
        if stroke.ctrl || stroke.alt {
            return None;
        }
        // With the chat beside the slides, what he types is for its box, wherever the focus is.
        if self.present_chat
            && let Some(id) = self.present_chat_of().map(String::from)
        {
            let message = match stroke.key {
                KeyName::Escape => PresentMsg::ToggleChat,
                KeyName::PageUp => PresentMsg::Step(-1),
                KeyName::PageDown => PresentMsg::Step(1),
                key => {
                    if let Some(typed) = key.typed(stroke.shift) {
                        self.type_into_box(&id, typed);
                    }
                    return Some(iced::widget::operation::focus(super::chat::box_id(&id)));
                }
            };
            return Some(self.present_message(message));
        }
        let message = match stroke.key {
            KeyName::Char('c') if !stroke.shift => PresentMsg::ToggleChat,
            KeyName::Escape if shown.zoomed => PresentMsg::Zoom,
            KeyName::Escape => PresentMsg::Close,
            KeyName::Left | KeyName::PageUp => PresentMsg::Step(-1),
            KeyName::Right | KeyName::PageDown | KeyName::Space => PresentMsg::Step(1),
            // Nothing types into the terminal hidden under the slides.
            KeyName::Char(_) => return Some(Task::none()),
            _ => return None,
        };
        Some(self.present_message(message))
    }

    /// The presentation over the whole window.
    pub(super) fn present_view(&self) -> Option<Element<'_, Message>> {
        let p = &self.palette;
        let shown = self.presentation.as_ref()?;
        let slide = shown.current()?;
        let to = |m: PresentMsg| Message::Present(m);
        let small = |label: String, message: PresentMsg| -> Element<'_, Message> {
            button(text(label).size(ty::SMALL).color(color(p.text.primary)))
                .padding([4, 12])
                .on_press(to(message))
                .style(move |_, status| secondary(p, status))
                .into()
        };
        let who = shown
            .session
            .as_deref()
            .and_then(|s| self.session(s))
            .map(|s| s.name.clone())
            .unwrap_or_default();
        let title =
            if shown.title.is_empty() { "Presentación".to_string() } else { shown.title.clone() };
        // The title wraps, so the buttons stay on screen however narrow the slides get.
        let mut header = row![
            column![
                text(title).size(ty::TITLE).font(UI_STRONG).color(color(p.text.primary)),
                text(who.clone()).size(ty::SMALL).color(color(p.text.tertiary)),
            ]
            .spacing(2)
            .width(Length::Fill),
            text(format!("{} de {}", shown.at + 1, shown.slides.len()))
                .size(ty::BODY)
                .color(color(p.text.secondary)),
        ]
        .spacing(12)
        .align_y(iced::Alignment::Center);
        if matches!(slide.slide.body, Body::Image(_)) {
            let zoom = if shown.zoomed { "Ajustar" } else { "Ampliar" };
            header = header.push(small(zoom.into(), PresentMsg::Zoom));
        }
        if file_of(&slide.slide.body).is_some() || matches!(slide.slide.body, Body::Url(_)) {
            header = header.push(small("Abrir aparte".into(), PresentMsg::OpenApart));
        }
        header = header.push(small("Comentar".into(), PresentMsg::Comment));
        let chat = if self.present_chat { "Ocultar chat" } else { "Chat al lado" };
        header = header.push(small(chat.into(), PresentMsg::ToggleChat));
        header = header.push(small("Cerrar".into(), PresentMsg::Close));
        let mut page = column![header].spacing(12);
        if let Some(title) = &slide.slide.title {
            page = page.push(
                text(title.clone())
                    .size(ty::HEADING)
                    .font(UI_STRONG)
                    .line_height(ty::HEADING_LINE)
                    .color(color(p.text.primary)),
            );
        }
        let body =
            container(self.slide_body(shown, slide)).width(Length::Fill).height(Length::Fill);
        let step = |label: &'static str, by: i32| -> Element<'_, Message> {
            button(text(label).size(28).color(color(p.text.primary)))
                .padding([8, 14])
                .on_press(to(PresentMsg::Step(by)))
                .style(move |_, status| ghost(p, status))
                .into()
        };
        page = page.push(
            row![step("‹", -1), body, step("›", 1)]
                .spacing(8)
                .align_y(iced::Alignment::Center)
                .height(Length::Fill),
        );
        if !slide.note.is_empty() {
            let session = shown.session.as_deref().unwrap_or_default();
            page = page.push(
                container(scrollable(
                    container(self.blocks_view(session, &slide.note)).padding([4, 12]),
                ))
                .max_height(NOTE_HEIGHT)
                .width(Length::Fill)
                .style(move |_| super::shell::elevated(p)),
            );
        }
        page = page.push(self.present_strip(shown));
        let slides = container(page.padding(20)).width(Length::FillPortion(SLIDES_PORTION));
        let content: Element<'_, Message> = match self.present_chat_of() {
            Some(id) => {
                let bar = row![
                    text(format!("Chat · {who}"))
                        .size(ty::SMALL)
                        .font(UI_STRONG)
                        .color(color(p.text.secondary))
                        .width(Length::Fill),
                    small("Ocultar chat".into(), PresentMsg::ToggleChat),
                ]
                .spacing(8)
                .padding([8, 12])
                .align_y(iced::Alignment::Center);
                row![
                    slides,
                    iced::widget::rule::vertical(1).style(move |_| super::shell::subtle_rule(p)),
                    column![bar, self.chat_view(id)]
                        .width(Length::FillPortion(CHAT_PORTION))
                        .height(Length::Fill),
                ]
                .into()
            }
            None => slides.width(Length::Fill).into(),
        };
        let layer = container(content).width(Length::Fill).height(Length::Fill).style(move |_| {
            container::Style {
                background: fill(color(p.bg.base)),
                text_color: Some(color(p.text.primary)),
                ..container::Style::default()
            }
        });
        Some(opaque(mouse_area(layer)))
    }

    /// The row of every slide, the one on screen lit, and the keys.
    fn present_strip<'a>(&'a self, shown: &'a Presentation) -> Element<'a, Message> {
        let p = &self.palette;
        let mut chips = row![].spacing(6);
        for (n, slide) in shown.slides.iter().enumerate() {
            let on = n == shown.at;
            let label = text(format!("{}. {}", n + 1, slide.name()))
                .size(ty::SMALL)
                .color(color(if on { p.text.primary } else { p.text.secondary }));
            chips = chips.push(
                button(label)
                    .padding([4, 10])
                    .on_press(Message::Present(PresentMsg::Go(n)))
                    .style(move |_, status| crate::controls::ghost_on(p, on, status)),
            );
        }
        let strip = scrollable(chips).direction(scrollable::Direction::Horizontal(
            scrollable::Scrollbar::new().width(4).scroller_width(4),
        ));
        column![
            strip,
            text(if self.present_chat {
                "Re Pág / Av Pág cambian de diapositiva · Esc oculta el chat"
            } else {
                "← anterior · → o Espacio siguiente · C chat al lado · Esc cierra"
            })
            .size(ty::MICRO)
            .color(color(p.text.tertiary)),
        ]
        .spacing(6)
        .into()
    }

    fn slide_body<'a>(&'a self, shown: &'a Presentation, slide: &'a Shown) -> Element<'a, Message> {
        let p = &self.palette;
        let note = |line: String| -> Element<'a, Message> {
            container(
                text(line).size(ty::READ).line_height(ty::READ_LINE).color(color(p.text.secondary)),
            )
            .center(Length::Fill)
            .into()
        };
        let picture = |path: &PathBuf, zoomed: bool| -> Element<'a, Message> {
            match shown.pictures.get(path) {
                Some(Picture::Ready(handle)) if zoomed => image::viewer(handle.clone())
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .min_scale(0.25)
                    .max_scale(8.0)
                    .into(),
                Some(Picture::Ready(handle)) => image(handle.clone())
                    .content_fit(iced::ContentFit::Contain)
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .into(),
                Some(Picture::Missing) => note(format!("No pude leer {}", path.display())),
                _ => note("Cargando…".into()),
            }
        };
        let session = shown.session.as_deref().unwrap_or_default();
        match &slide.slide.body {
            Body::Image(path) => picture(path, shown.zoomed),
            Body::Grid(paths) => {
                let mut grid = row![].spacing(12).height(Length::Fill);
                for path in paths {
                    let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
                    grid = grid.push(
                        column![
                            picture(path, false),
                            text(name.unwrap_or_default())
                                .size(ty::SMALL)
                                .color(color(p.text.secondary)),
                        ]
                        .spacing(6)
                        .align_x(iced::Alignment::Center)
                        .width(Length::Fill),
                    );
                }
                grid.into()
            }
            Body::Markdown(_) | Body::Component(_) => scrollable(
                container(container(self.blocks_view(session, &slide.blocks)).max_width(960))
                    .center_x(Length::Fill)
                    .padding([8, 16]),
            )
            .height(Length::Fill)
            .into(),
            Body::Url(url) if !embeddable(url) => container(
                column![
                    text(url.clone()).size(ty::READ).color(color(p.text.primary)),
                    button(text("Abrir en el navegador").size(ty::BODY))
                        .padding([6, 14])
                        .on_press(Message::Present(PresentMsg::OpenApart))
                        .style(move |_, status| secondary(p, status)),
                ]
                .spacing(12)
                .align_x(iced::Alignment::Center),
            )
            .center(Length::Fill)
            .into(),
            body => {
                if !web::INSIDE {
                    let what = label(body);
                    return note(format!("Este {what} se abre aparte: «Abrir aparte» arriba."));
                }
                let web = &self.present_web;
                web.mark_drawn();
                let waiting = note("Cargando…".into());
                let place = canvas(web::Place { web }).width(Length::Fill).height(Length::Fill);
                stack![waiting, place].width(Length::Fill).height(Length::Fill).into()
            }
        }
    }
}
