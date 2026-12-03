//! "Conectar teléfono": turns the phone server on, says what Tailscale still needs, shows a
//! pairing code as a QR with its countdown, and lists the connected phones (`docs/phone.md`).
//!
//! Every change goes through `hangard`, which owns the server and `config.json`; while the
//! screen is open it asks for the state every [`POLL_EVERY_MS`], which is how a phone pairing
//! shows up here.

use crate::typography as ty;
use hangar_core::pairing::{self, Code, Qr};
use hangar_core::view;
use hangar_proto::{PhoneAction, PhoneState};
use iced::widget::{Space, column, container, image, row, scrollable, text};
use iced::{Element, Length, Task};

use super::overlays::hint;
use super::{App, Message, Overlay, UI_MEDIUM, UI_STRONG, background, color, now_ms};
use crate::controls;

/// How often the open screen asks the daemon for the state.
const POLL_EVERY_MS: u64 = 2_000;
/// How long a request may wait for the daemon; Tailscale alone can take seconds.
const ANSWER_WITHIN: std::time::Duration = std::time::Duration::from_secs(20);
/// Screen pixels per QR module, and the light margin around it in modules.
const QR_MODULE: u32 = 8;
const QR_MARGIN: u32 = 4;
/// How big the QR is drawn.
const QR_SIDE: f32 = 280.0;

/// What the screen asks of the window.
#[derive(Clone, Debug)]
pub enum PhoneMsg {
    Switch(bool),
    Serve,
    Revoke(String),
    NewCode,
    /// The daemon's answer to an action.
    Answer(PhoneAction, Box<hangar_client::PhoneReply>),
}

/// The screen's state between frames.
#[derive(Default)]
pub struct PhoneScreen {
    state: Option<PhoneState>,
    error: Option<String>,
    /// A request is on its way, so the poll does not pile another on it.
    busy: bool,
    asked_ms: u64,
    /// The code on screen.
    code: Option<Code>,
    /// The QR of the link on screen, drawn once per link.
    qr: Option<(String, image::Handle)>,
    /// The name of the phone that used the code on screen.
    paired: Option<String>,
}

impl App {
    /// Opens the screen and asks for the state; a code follows when the server runs.
    pub(super) fn phone_open(&mut self) -> Task<Message> {
        self.overlay = Overlay::Phone;
        self.phone.paired = None;
        self.phone.error = None;
        self.phone_ask(PhoneAction::Status)
    }

    pub(super) fn phone_message(&mut self, message: PhoneMsg) -> Task<Message> {
        match message {
            PhoneMsg::Switch(on) => self.phone_ask(PhoneAction::Enable { on }),
            PhoneMsg::Serve => self.phone_ask(PhoneAction::Serve),
            PhoneMsg::Revoke(device) => self.phone_ask(PhoneAction::Revoke { device }),
            PhoneMsg::NewCode => {
                self.phone.paired = None;
                self.phone.code = None;
                self.phone_ask(PhoneAction::Pair)
            }
            PhoneMsg::Answer(action, reply) => self.phone_answer(action, *reply),
        }
    }

    /// On the window's tick: the state again, and a new code when the one on screen expired.
    pub(super) fn phone_tick(&mut self) -> Task<Message> {
        let now = now_ms();
        if !matches!(self.overlay, Overlay::Phone)
            || self.phone.busy
            || now.saturating_sub(self.phone.asked_ms) < POLL_EVERY_MS
        {
            return Task::none();
        }
        self.phone_ask(PhoneAction::Status)
    }

    fn phone_ask(&mut self, action: PhoneAction) -> Task<Message> {
        let Some(link) = self.daemon().cloned() else {
            self.phone.error = Some("Sin conexión con hangard.".into());
            return Task::none();
        };
        self.phone.busy = true;
        self.phone.asked_ms = now_ms();
        let answer = link.phone_control(action.clone());
        background(move || {
            let reply = answer.recv_timeout(ANSWER_WITHIN).unwrap_or_else(|_| {
                Err("hangard no contestó. Si sigue así, reinicialo: es anterior a esta pantalla."
                    .into())
            });
            Message::Phone(PhoneMsg::Answer(action, Box::new(reply)))
        })
    }

    fn phone_answer(
        &mut self,
        action: PhoneAction,
        reply: hangar_client::PhoneReply,
    ) -> Task<Message> {
        self.phone.busy = false;
        let (state, error) = match reply {
            Ok(answer) => answer,
            Err(e) => {
                self.phone.error = Some(e);
                return Task::none();
            }
        };
        self.phone.error = error;
        if action == PhoneAction::Pair && self.phone.error.is_none() {
            self.phone.code = state.pairings.last().cloned();
        }
        // The code on screen, as the daemon knows it now: used, or still waiting.
        if let Some(code) = &self.phone.code {
            match state.pairings.iter().find(|c| c.code == code.code) {
                Some(known) => {
                    if let Some(paired) = &known.paired {
                        self.phone.paired = Some(paired.name.clone());
                    }
                }
                None => self.phone.code = None,
            }
        }
        if state.listening.is_none() {
            self.phone.code = None;
            self.phone.qr = None;
        }
        let link = self.phone.code.as_ref().map(|c| pairing::link(&state.base, &c.code));
        if self.phone.qr.as_ref().map(|(l, _)| l) != link.as_ref() {
            self.phone.qr = link.and_then(|link| qr_image(&link).map(|handle| (link, handle)));
        }
        let expired = self.phone.code.as_ref().is_none_or(|c| now_ms() >= c.expires_ms);
        let wants_code = matches!(self.overlay, Overlay::Phone)
            && state.listening.is_some()
            && self.phone.paired.is_none()
            && self.phone.error.is_none()
            && expired;
        self.phone.state = Some(state);
        match wants_code {
            true => self.phone_ask(PhoneAction::Pair),
            false => Task::none(),
        }
    }

    /// Whether the screen shows a countdown, which needs the clock.
    pub(super) fn phone_ticks(&self) -> bool {
        matches!(self.overlay, Overlay::Phone)
    }

    pub(super) fn phone_view(&self) -> Element<'_, Message> {
        let p = &self.palette;
        let secondary = color(p.text.secondary);
        let tertiary = color(p.text.tertiary);
        let mut body = column![
            text("Conectar teléfono").font(UI_STRONG).size(ty::HEADING),
            text(
                "Escaneá el código con la cámara del teléfono: abre Hangar en el navegador y \
                 queda conectado, sin copiar tokens."
            )
            .size(ty::SMALL)
            .color(tertiary),
        ]
        .spacing(12)
        .padding(24)
        .max_width(720);
        let Some(state) = &self.phone.state else {
            let waiting =
                self.phone.error.clone().unwrap_or_else(|| "Preguntando a hangard…".into());
            body = body.push(text(waiting).size(ty::BODY).color(secondary));
            return container(scrollable(body)).width(Length::Fill).height(Length::Fill).into();
        };

        // The switch.
        let (status, button_label, kind) = match (state.enabled, state.listening) {
            (_, Some(port)) => {
                (format!("Encendido en 127.0.0.1:{port}"), "Apagar", controls::Kind::Secondary)
            }
            (true, None) => (
                "Encendido, pero no pudo escuchar".to_string(),
                "Reintentar",
                controls::Kind::Primary,
            ),
            (false, None) => ("Apagado".to_string(), "Encender", controls::Kind::Primary),
        };
        let on = state.listening.is_none();
        let switch = controls::labelled(
            text(button_label).size(ty::BODY),
            kind,
            controls::SMALL,
            (!self.phone.busy).then_some(Message::Phone(PhoneMsg::Switch(on))),
            p,
        );
        body = body.push(
            row![
                column![
                    text("Servidor del teléfono").font(UI_MEDIUM).size(ty::BODY),
                    text(status).size(ty::SMALL).color(secondary),
                ]
                .spacing(2),
                Space::new().width(Length::Fill),
                switch,
            ]
            .align_y(iced::Alignment::Center),
        );
        if let Some(error) = &self.phone.error {
            body = body.push(text(error.clone()).size(ty::SMALL).color(color(p.status.danger)));
        }

        // Tailscale, with the one next step.
        let tailscale = &state.tailscale;
        let line = match (tailscale.next_step(), &tailscale.url) {
            (None, Some(url)) => format!("Tailscale: publicado en {url}"),
            (Some(step), _) => format!("Tailscale: {step}"),
            (None, None) => "Tailscale: listo".to_string(),
        };
        let mut ts = row![text(line).size(ty::SMALL).color(secondary)]
            .spacing(10)
            .align_y(iced::Alignment::Center);
        if tailscale.installed && tailscale.logged_in && !tailscale.published {
            ts = ts.push(Space::new().width(Length::Fill));
            ts = ts.push(controls::labelled(
                text("Publicar en Tailscale").size(ty::BODY),
                controls::Kind::Secondary,
                controls::SMALL,
                (!self.phone.busy).then_some(Message::Phone(PhoneMsg::Serve)),
                p,
            ));
        }
        body = body.push(ts);

        // The code.
        if state.listening.is_some() {
            body = body.push(self.phone_code_view(state));
        }

        // The phones.
        body = body.push(
            text(format!("Teléfonos conectados ({})", state.devices.len()))
                .font(UI_MEDIUM)
                .size(ty::SMALL)
                .color(tertiary),
        );
        if state.devices.is_empty() {
            body = body.push(text("Ninguno todavía.").size(ty::SMALL).color(secondary));
        }
        let now = now_ms();
        for device in &state.devices {
            let seen = match device.last_seen {
                0 => "nunca usado".to_string(),
                at => format!("usado {}", view::humanize_age(now.saturating_sub(at))),
            };
            body = body.push(
                row![
                    column![
                        text(device.name.clone()).size(ty::BODY),
                        text(format!(
                            "conectado {} · {seen}",
                            view::humanize_age(now.saturating_sub(device.created))
                        ))
                        .size(ty::SMALL)
                        .color(tertiary),
                    ]
                    .spacing(2),
                    Space::new().width(Length::Fill),
                    controls::labelled(
                        text("Desconectar").size(ty::BODY),
                        controls::Kind::DangerSoft,
                        controls::SMALL,
                        Some(Message::Phone(PhoneMsg::Revoke(device.id.clone()))),
                        p,
                    ),
                ]
                .align_y(iced::Alignment::Center),
            );
        }
        body = body.push(hint("Esc cierra", p));
        container(scrollable(body)).width(Length::Fill).height(Length::Fill).into()
    }

    fn phone_code_view(&self, state: &PhoneState) -> Element<'_, Message> {
        let p = &self.palette;
        let secondary = color(p.text.secondary);
        let another = |label: &'static str| {
            controls::labelled(
                text(label).size(ty::BODY),
                controls::Kind::Secondary,
                controls::SMALL,
                (!self.phone.busy).then_some(Message::Phone(PhoneMsg::NewCode)),
                p,
            )
        };
        if let Some(name) = &self.phone.paired {
            return column![
                text(format!("Listo: {name} quedó conectado."))
                    .font(UI_STRONG)
                    .size(ty::TITLE)
                    .color(color(p.state.done)),
                another("Conectar otro teléfono"),
            ]
            .spacing(10)
            .into();
        }
        let Some(code) = &self.phone.code else {
            return text("Generando un código…").size(ty::BODY).color(secondary).into();
        };
        let left = code.expires_ms.saturating_sub(now_ms()) / 1000;
        let mut shown = column![].spacing(8).align_x(iced::Alignment::Center);
        if let Some((_, handle)) = &self.phone.qr {
            shown = shown.push(
                image(handle.clone())
                    .width(Length::Fixed(QR_SIDE))
                    .height(Length::Fixed(QR_SIDE))
                    .filter_method(image::FilterMethod::Nearest),
            );
        }
        shown = shown.push(text(spaced(&code.code)).font(UI_STRONG).size(ty::TITLE));
        shown = shown.push(
            text(format!("Vence en {}:{:02} · sirve una vez", left / 60, left % 60))
                .size(ty::SMALL)
                .color(secondary),
        );
        shown = shown.push(
            text(pairing::link(&state.base, &code.code))
                .size(ty::SMALL)
                .color(color(p.text.tertiary)),
        );
        if !state.tailscale.published {
            shown = shown.push(
                text("Hasta que publiques en Tailscale, este link solo abre en esta máquina.")
                    .size(ty::SMALL)
                    .color(color(p.state.needs)),
            );
        }
        shown = shown.push(another("Otro código"));
        container(shown).width(Length::Fill).center_x(Length::Fill).into()
    }
}

/// A code as two groups of four, easier to read out.
fn spaced(code: &str) -> String {
    match code.len() {
        8 => format!("{} {}", &code[..4], &code[4..]),
        _ => code.to_string(),
    }
}

/// The QR of `link` as a picture. Black on white whatever the theme: that is what a phone's
/// camera reads, so these two are not theme colours.
fn qr_image(link: &str) -> Option<image::Handle> {
    let qr = Qr::of(link)?;
    let side = (qr.width as u32 + 2 * QR_MARGIN) * QR_MODULE;
    let mut pixels = Vec::with_capacity((side * side * 4) as usize);
    for py in 0..side {
        for px in 0..side {
            let x = (px / QR_MODULE) as isize - QR_MARGIN as isize;
            let y = (py / QR_MODULE) as isize - QR_MARGIN as isize;
            let shade = if qr.at(x, y) { 0 } else { 255 };
            pixels.extend_from_slice(&[shade, shade, shade, 255]);
        }
    }
    Some(image::Handle::from_rgba(side, side, pixels))
}

#[cfg(test)]
mod tests {
    use super::super::ui_tests::{app, run, ui};
    use super::super::{App, Message, Overlay};
    use super::*;
    use hangar_core::pairing::Paired;
    use hangar_proto::PhoneDevice;

    fn state(code: Option<Code>) -> PhoneState {
        PhoneState {
            enabled: true,
            port: 4477,
            listening: Some(4477),
            base: "http://127.0.0.1:4477".into(),
            devices: vec![PhoneDevice {
                id: "d1".into(),
                name: "Pixel de prueba".into(),
                created: now_ms() - 3_600_000,
                last_seen: now_ms() - 60_000,
            }],
            pairings: code.into_iter().collect(),
            ..PhoneState::default()
        }
    }

    fn code() -> Code {
        Code {
            code: "ABCD2345".into(),
            created_ms: now_ms(),
            expires_ms: now_ms() + 600_000,
            paired: None,
        }
    }

    fn answer(app: &mut App, action: PhoneAction, state: PhoneState) {
        let reply = Ok((state, None));
        let _ = app.update(Message::Phone(PhoneMsg::Answer(action, Box::new(reply))));
    }

    #[test]
    fn the_palette_opens_the_phone_screen() {
        assert!(crate::quick::ACTIONS.iter().any(|(label, _, action)| {
            *label == "Conectar teléfono" && *action == Some(crate::keymap::Action::Phone)
        }));
        let (mut app, _) = app();
        let _ = app.update(Message::OpenPhone);
        assert!(matches!(app.overlay, Overlay::Phone));
        assert!(ui(&app).find("Conectar teléfono").is_ok());
    }

    #[test]
    fn a_code_shows_as_a_qr_with_its_countdown_and_the_devices() {
        let (mut app, _) = app();
        let _ = app.update(Message::OpenPhone);
        answer(&mut app, PhoneAction::Pair, state(Some(code())));
        assert!(app.phone.qr.is_some(), "the QR is drawn");
        let mut ui = ui(&app);
        for part in ["ABCD 2345", "Encendido en 127.0.0.1:4477", "Pixel de prueba", "Desconectar"] {
            assert!(ui.find(part).is_ok(), "{part:?} is on screen");
        }
        assert!(ui.find("http://127.0.0.1:4477/#pair=ABCD2345").is_ok());
        let messages: Vec<Message> = {
            ui.click("Desconectar").expect("the button");
            ui.into_messages().collect()
        };
        assert!(
            messages
                .iter()
                .any(|m| matches!(m, Message::Phone(PhoneMsg::Revoke(id)) if id == "d1"))
        );
    }

    #[test]
    fn a_phone_using_the_code_shows_the_success_state() {
        let (mut app, _) = app();
        let _ = app.update(Message::OpenPhone);
        answer(&mut app, PhoneAction::Pair, state(Some(code())));
        let mut used = code();
        used.paired = Some(Paired { device: "d2".into(), name: "iPhone".into() });
        answer(&mut app, PhoneAction::Status, state(Some(used)));
        assert!(ui(&app).find("Listo: iPhone quedó conectado.").is_ok());
        let messages: Vec<Message> = {
            let mut ui = ui(&app);
            ui.click("Conectar otro teléfono").expect("the button");
            ui.into_messages().collect()
        };
        run(&mut app, messages);
        assert!(app.phone.paired.is_none() && app.phone.code.is_none(), "a new code is asked");
    }

    #[test]
    fn an_off_server_offers_to_turn_it_on() {
        let (mut app, _) = app();
        let _ = app.update(Message::OpenPhone);
        let off = PhoneState { enabled: false, listening: None, ..state(None) };
        answer(&mut app, PhoneAction::Status, off);
        let mut ui = ui(&app);
        assert!(ui.find("Apagado").is_ok());
        assert!(ui.find("Tailscale: Instalá Tailscale en esta máquina y en el teléfono.").is_ok());
        ui.click("Encender").expect("the switch");
        let messages: Vec<Message> = ui.into_messages().collect();
        assert!(messages.iter().any(|m| matches!(m, Message::Phone(PhoneMsg::Switch(true)))));
    }

    #[test]
    fn a_code_is_two_groups_of_four() {
        assert_eq!(spaced("ABCD2345"), "ABCD 2345");
        assert!(qr_image("https://box.ts.net/#pair=ABCD2345").is_some());
    }
}
