//! The Contexto panel on the right of the main area (`docs/client-improvements.md` item 7) and
//! the "No molestar" picker (item 10).

use crate::typography as ty;
use iced::widget::{Space, button, column, container, opaque, row, scrollable, text, tooltip};
use iced::{Border, Element, Length};

use super::shell::{elevated, fill, hover_tip, tip_box_owned};
use super::{App, Message, UI_MEDIUM, UI_STRONG, color, now_ms};
use crate::context::{self, Context};
use crate::controls;
use crate::icons::{self, Icon};
use crate::terminal_view::SYMBOLS;
use crate::tokens::Theme as Palette;

/// How wide the Contexto panel is.
const WIDTH: f32 = 320.0;

impl App {
    /// The Contexto panel of the focused session, when it is open.
    pub(super) fn context_view(&self) -> Option<Element<'_, Message>> {
        if !self.context_open {
            return None;
        }
        let p = &self.palette;
        let id = self.focused()?;
        let card = self.card(id)?;
        let folder = self.session(id).map(|s| s.folder.clone())?;
        let branch = self.branches.get(&folder).map(|(b, _)| b);
        let open = self.open_links(&card);
        let footer = (card.estado.clone(), card.need.clone());
        let ctx = context::build(self.details.get(id), footer, &open, &card.links, branch);
        let mut body = column![
            row![
                text("Contexto").font(UI_STRONG).size(ty::READ),
                Space::new().width(Length::Fill),
                text("Ctrl+Space c").font(ty::UI).size(ty::MICRO).color(color(p.text.tertiary)),
            ]
            .align_y(iced::Alignment::Center)
        ]
        .spacing(14)
        .padding(16);
        body = body.push(footer_section(&ctx, p));
        body = body.push(pr_section(&ctx, p));
        body = body.push(tickets_section(&ctx, p));
        body = body.push(servers_section(&ctx, p));
        body = body.push(section(
            "Rama",
            vec![
                controls::with_icon(
                    Icon::Branch,
                    color(p.text.tertiary),
                    text(card.branch.clone()).font(ty::UI).size(ty::SMALL),
                ),
                text(match &ctx.branch {
                    Some(branch) => branch.line(),
                    None if self.branches_reading.contains(&folder) => "leyendo la rama…".into(),
                    None => "sin rama remota con qué comparar".into(),
                })
                .size(ty::SMALL)
                .color(color(p.text.secondary))
                .into(),
            ],
            p,
        ));
        // Artifacts first, with their titles, then the other links by name, never by URL.
        let shown = hangar_core::session_links::preview_titled(&ctx.links, &card.link_info, 40);
        let (made, other): (Vec<_>, Vec<_>) =
            shown.iter().partition(|l| l.kind == hangar_core::session_links::Kind::Artifact);
        if !made.is_empty() {
            let rows = made.iter().map(|l| super::artifacts::link_row(id, l, p)).collect();
            body = body.push(section("Artifacts", rows, p));
        }
        if !other.is_empty() {
            let rows = other.iter().map(|l| super::artifacts::link_row(id, l, p)).collect();
            body = body.push(section("Links", rows, p));
        }
        let panel =
            container(scrollable(body)).width(WIDTH).height(Length::Fill).style(move |_| {
                container::Style {
                    background: fill(color(p.bg.panel)),
                    border: Border {
                        color: color(p.border.subtle),
                        width: 1.0,
                        radius: 0.0.into(),
                    },
                    ..container::Style::default()
                }
            });
        Some(panel.into())
    }

    /// "No molestar": how long, at the bottom of the window like the leader's guide.
    pub(super) fn quiet_picker_view(&self) -> Option<Element<'_, Message>> {
        if !self.quiet_picker {
            return None;
        }
        let p = &self.palette;
        let now = now_ms();
        let choice = |key: char, label: &'static str| -> Element<'_, Message> {
            let until = context::quiet_until(key, now).unwrap_or(None);
            button(
                row![
                    text(key.to_string())
                        .font(ty::UI)
                        .size(ty::BODY)
                        .color(color(p.accent.default)),
                    text(label).size(ty::BODY),
                ]
                .spacing(8),
            )
            .padding([4, 10])
            .on_press(Message::QuietSet(true, until))
            .style(move |_, status| row_style(p, status))
            .into()
        };
        let mut choices = row![
            choice('1', "30 minutos"),
            choice('2', "1 hora"),
            choice('0', "hasta que lo apague"),
        ]
        .spacing(8);
        if self.quiet.is_some() {
            choices = choices.push(
                button(
                    row![
                        text("x").font(ty::UI).size(ty::BODY).color(color(p.accent.default)),
                        text("apagarlo").size(ty::BODY),
                    ]
                    .spacing(8),
                )
                .padding([4, 10])
                .on_press(Message::QuietSet(false, None))
                .style(move |_, status| row_style(p, status)),
            );
        }
        let said = match &self.quiet {
            Some(quiet) => context::quiet_label(quiet, now),
            None => {
                "No molestar: los avisos esperan y lo que pase queda en \"Mientras no estabas\"."
                    .into()
            }
        };
        let panel = container(
            column![
                text(said).font(UI_STRONG).size(ty::BODY),
                choices,
                text("Esc cierra").size(ty::MICRO).color(color(p.text.tertiary)),
            ]
            .spacing(10),
        )
        .padding([12, 16])
        .style(move |_| elevated(p));
        let placed = container(opaque(panel)).padding([32, 60]).align_bottom(Length::Fill);
        Some(super::shell::with_backdrop(placed.into(), Message::QuietPicker(false)))
    }
}

fn row_style(p: &Palette, status: button::Status) -> button::Style {
    controls::secondary(p, status)
}

fn section<'a>(
    title: &'static str,
    rows: Vec<Element<'a, Message>>,
    p: &'a Palette,
) -> Element<'a, Message> {
    let mut out =
        column![text(title).font(UI_MEDIUM).size(ty::SMALL).color(color(p.text.tertiary))]
            .spacing(6);
    for row in rows {
        out = out.push(row);
    }
    out.into()
}

fn link_button<'a>(label: String, url: String, p: &'a Palette) -> Element<'a, Message> {
    let tip = url.clone();
    let open = button(ty::link(label, ty::SMALL, color(p.accent.default)))
        .padding([3, 8])
        .on_press(Message::OpenUrl(url))
        .style(move |_, status| row_style(p, status));
    hover_tip(open, tip_box_owned(tip, p), tooltip::Position::Left).into()
}

fn footer_section<'a>(ctx: &Context, p: &'a Palette) -> Element<'a, Message> {
    let estado = ctx.estado.clone().unwrap_or_else(|| "sin línea de estado todavía".into());
    let mut rows: Vec<Element<'a, Message>> = vec![controls::with_icon(
        Icon::MapPin,
        color(p.text.tertiary),
        text(estado).size(ty::BODY).color(color(p.text.primary)),
    )];
    if let Some(need) = &ctx.need {
        let asks = need.starts_with("te necesita");
        let tint = color(if asks { p.state.needs } else { p.text.secondary });
        rows.push(controls::with_icon(
            if asks { Icon::Alert } else { Icon::ChevronRight },
            tint,
            text(need.clone())
                .size(ty::BODY)
                .font(if asks { UI_MEDIUM } else { super::UI })
                .color(tint),
        ));
    }
    section("Dónde quedó", rows, p)
}

fn pr_section<'a>(ctx: &Context, p: &'a Palette) -> Element<'a, Message> {
    let Some(pr) = &ctx.pr else {
        return section(
            "Pull request",
            vec![
                text("esta rama no tiene pull request")
                    .size(ty::SMALL)
                    .color(color(p.text.secondary))
                    .into(),
            ],
            p,
        );
    };
    let (mark, shade) = match pr.ci {
        Some(true) => (Some(Icon::Check), p.state.working),
        Some(false) => (Some(Icon::Failed), p.status.danger),
        None => (None, p.text.tertiary),
    };
    let mark: Element<'a, Message> = match mark {
        Some(mark) => icons::icon(mark, icons::TINY, color(shade)).into(),
        None => text("…").font(SYMBOLS).size(12).color(color(shade)).into(),
    };
    let mut rows: Vec<Element<'a, Message>> = vec![
        text(format!("#{} {}", pr.number, pr.title)).font(UI_MEDIUM).size(ty::BODY).into(),
        row![
            text(pr.state).size(ty::SMALL).color(color(p.text.secondary)),
            mark,
            text(pr.checks.clone()).size(ty::SMALL).color(color(p.text.secondary)),
        ]
        .spacing(8)
        .into(),
    ];
    if !pr.failed.is_empty() {
        rows.push(
            text(format!("falló: {}", pr.failed.join(", ")))
                .size(ty::SMALL)
                .color(color(p.status.danger))
                .into(),
        );
    }
    if let Some(review) = pr.review {
        let shade = if review == "piden cambios" { p.state.needs } else { p.text.secondary };
        rows.push(text(format!("revisión: {review}")).size(ty::SMALL).color(color(shade)).into());
    }
    rows.push(link_button("Abrir el pull request (g p)".into(), pr.url.clone(), p));
    section("Pull request", rows, p)
}

fn tickets_section<'a>(ctx: &Context, p: &'a Palette) -> Element<'a, Message> {
    let rows = match ctx.tickets.is_empty() {
        true => vec![
            text("sin ticket en el título ni en la rama")
                .size(ty::SMALL)
                .color(color(p.text.secondary))
                .into(),
        ],
        false => ctx
            .tickets
            .iter()
            .map(|(label, url)| link_button(label.clone(), url.clone(), p))
            .collect(),
    };
    section("Ticket", rows, p)
}

fn servers_section<'a>(ctx: &Context, p: &'a Palette) -> Element<'a, Message> {
    if ctx.servers.is_empty() {
        return section(
            "Servidores locales",
            vec![
                text("ninguno de Portless corre en este worktree")
                    .size(ty::SMALL)
                    .color(color(p.text.secondary))
                    .into(),
            ],
            p,
        );
    }
    let rows = ctx
        .servers
        .iter()
        .map(|server| {
            let dot = text("●").font(SYMBOLS).size(10).color(color(if server.alive {
                p.state.working
            } else {
                p.text.tertiary
            }));
            row![dot, link_button(server.name.clone(), server.url.clone(), p)]
                .spacing(6)
                .align_y(iced::Alignment::Center)
                .into()
        })
        .collect();
    section("Servidores locales", rows, p)
}
