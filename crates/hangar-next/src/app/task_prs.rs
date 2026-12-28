//! The Pull requests tab of a session. "Esta tarea" groups its task's pull requests into the
//! ones it opened, its branch's, the ones its agent named and the ones of other sessions of the
//! task; "Todas las sesiones" lists every session's, by repository. Both filter by state,
//! origin, repository and text. Each pull request shows its whole title, author, branches,
//! size, review and checks; a click opens it in the browser, and "Ver cambios" opens its
//! branch's diff in Hangar when a session has it.

use hangar_core::task_prs::{Origin, SessionPrs, TaskPr, all_prs, task_prs};
use iced::widget::pane_grid::Pane;
use iced::widget::{Space, button, column, container, row, scrollable, text, text_input, tooltip};
use iced::{Border, Color, Element, Length};

use super::header_menu::{Group, button_id};
use super::panes::View;
use super::shell::{fill, hover_tip, tip_box, tip_box_owned};
use super::{App, Message, UI_STRONG, color};
use crate::controls;
use crate::icons::{self, Icon};
use crate::tokens::Theme as Palette;
use crate::typography as ty;

/// What the tab says while the task has none.
pub const EMPTY: &str = "Ninguno todavía. Aparecen los que esta sesión abrió, el de su rama, los \
que su agente nombró en sus respuestas, los que adjuntaste con hangar link y los de otras \
sesiones del mismo ticket.";

/// The task's sections, in order.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    Opened,
    Branch,
    Named,
    Others,
}

impl Section {
    fn title(self) -> &'static str {
        match self {
            Section::Opened => "Abiertos en esta sesión",
            Section::Branch => "De la rama de esta sesión",
            Section::Named => "Nombrados en la conversación",
            Section::Others => "De otras sesiones de la tarea",
        }
    }

    fn about(self) -> &'static str {
        match self {
            Section::Opened => "Los que el agente de esta sesión creó con gh pr create.",
            Section::Branch => "El de la rama que tiene su carpeta.",
            Section::Named => "Los que el agente escribió en sus respuestas o adjuntaste.",
            Section::Others => "Los de las sesiones con el mismo ticket o la misma carpeta.",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Section::Opened => Icon::PullRequest,
            Section::Branch => Icon::Branch,
            Section::Named => Icon::Message,
            Section::Others => Icon::Columns,
        }
    }

    /// The colour of its bar and icon, so each section reads apart at a glance.
    fn tint(self, p: &Palette) -> Color {
        color(match self {
            Section::Opened => p.accent.default,
            Section::Branch => p.pr.open,
            Section::Named => p.pr.draft,
            Section::Others => p.text.tertiary,
        })
    }
}

const SECTIONS: [Section; 4] = [Section::Opened, Section::Branch, Section::Named, Section::Others];

fn section_of(me: &str, origin: &Origin) -> Section {
    match origin {
        Origin::Created { session } if session == me => Section::Opened,
        Origin::Branch { session } if session == me => Section::Branch,
        Origin::Mentioned { session } if session == me => Section::Named,
        _ => Section::Others,
    }
}

/// Which pull requests the tab shows, kept while the window runs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PrsFilter {
    /// Every session's instead of the task's.
    pub all: bool,
    pub state: StateFilter,
    pub origin: OriginFilter,
    /// `owner/repo`, or every repository.
    pub repo: Option<String>,
    pub query: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StateFilter {
    #[default]
    Any,
    /// Open and draft: they still need something.
    Waiting,
    Merged,
    Closed,
}

impl StateFilter {
    const ALL: [StateFilter; 4] =
        [StateFilter::Any, StateFilter::Waiting, StateFilter::Merged, StateFilter::Closed];

    fn label(self) -> &'static str {
        match self {
            StateFilter::Any => "Todos",
            StateFilter::Waiting => "Sin integrar",
            StateFilter::Merged => "Integrados",
            StateFilter::Closed => "Cerrados",
        }
    }

    fn keeps(self, pr: &TaskPr) -> bool {
        matches!(
            (self, pr.state.as_deref()),
            (StateFilter::Any, _)
                | (StateFilter::Waiting, Some("open" | "draft") | None)
                | (StateFilter::Merged, Some("merged"))
                | (StateFilter::Closed, Some("closed"))
        )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OriginFilter {
    #[default]
    Any,
    Opened,
    Branch,
    Named,
}

impl OriginFilter {
    const ALL: [OriginFilter; 4] =
        [OriginFilter::Any, OriginFilter::Opened, OriginFilter::Branch, OriginFilter::Named];

    fn label(self) -> &'static str {
        match self {
            OriginFilter::Any => "Cualquier origen",
            OriginFilter::Opened => "Abiertos por una sesión",
            OriginFilter::Branch => "De una rama",
            OriginFilter::Named => "Nombrados",
        }
    }

    fn keeps(self, pr: &TaskPr) -> bool {
        matches!(
            (self, &pr.origin),
            (OriginFilter::Any, _)
                | (OriginFilter::Opened, Origin::Created { .. })
                | (OriginFilter::Branch, Origin::Branch { .. })
                | (OriginFilter::Named, Origin::Mentioned { .. })
        )
    }
}

/// A change to the tab's filters.
#[derive(Clone, Debug)]
pub enum PrsMsg {
    All(bool),
    State(StateFilter),
    Origin(OriginFilter),
    Repo(Option<String>),
    Query(String),
}

impl PrsFilter {
    pub fn update(&mut self, msg: PrsMsg) {
        match msg {
            PrsMsg::All(all) => self.all = all,
            PrsMsg::State(state) => self.state = state,
            PrsMsg::Origin(origin) => self.origin = origin,
            PrsMsg::Repo(repo) => self.repo = repo,
            PrsMsg::Query(query) => self.query = query,
        }
    }

    /// Whether `pr` passes every filter but the scope; `titles` names the sessions, so a
    /// search finds a pull request by the session it came from too.
    fn keeps(&self, pr: &TaskPr, session: &str) -> bool {
        let query = self.query.trim().to_lowercase();
        let text = || {
            let facts = pr.facts.as_ref();
            [
                pr.title.as_deref().unwrap_or_default(),
                &pr.repo,
                &pr.number.to_string(),
                facts.map(|f| f.author.as_str()).unwrap_or_default(),
                facts.map(|f| f.head.as_str()).unwrap_or_default(),
                session,
            ]
            .join(" ")
            .to_lowercase()
        };
        self.state.keeps(pr)
            && self.origin.keeps(pr)
            && self.repo.as_ref().is_none_or(|r| *r == pr.repo)
            && (query.is_empty() || query.split_whitespace().all(|w| text().contains(w)))
    }
}

/// "por @alex · feat/x → main · +120 −8 en 5 archivos", with what `gh` told.
fn who_line(pr: &TaskPr) -> String {
    let Some(facts) = &pr.facts else { return String::new() };
    let mut parts = Vec::new();
    if !facts.author.is_empty() {
        parts.push(format!("por @{}", facts.author));
    }
    if !facts.head.is_empty() && !facts.base.is_empty() {
        parts.push(format!("{} → {}", facts.head, facts.base));
    }
    if facts.additions + facts.deletions > 0 {
        let files = match facts.files {
            0 => String::new(),
            1 => " en 1 archivo".into(),
            n => format!(" en {n} archivos"),
        };
        parts.push(format!("+{} −{}{files}", facts.additions, facts.deletions));
    }
    parts.join(" · ")
}

impl App {
    /// The pull requests of `id`'s task, from every session the window knows.
    pub(super) fn task_prs_of(&self, id: &str) -> Vec<TaskPr> {
        self.with_sessions(|sessions| task_prs(id, sessions))
    }

    /// Every session's pull requests.
    pub(super) fn all_prs(&self) -> Vec<TaskPr> {
        self.with_sessions(all_prs)
    }

    fn with_sessions(&self, pick: impl FnOnce(&[SessionPrs<'_>]) -> Vec<TaskPr>) -> Vec<TaskPr> {
        let cards: Vec<(crate::cards::Card, std::path::PathBuf)> = self
            .snapshot
            .sessions
            .iter()
            .filter_map(|s| self.card(&s.id).map(|c| (c, s.folder.clone())))
            .collect();
        let sessions: Vec<SessionPrs<'_>> = cards
            .iter()
            .map(|(card, folder)| SessionPrs {
                id: &card.id,
                title: &card.title,
                branch: &card.branch_name,
                folder,
                branch_pr: self.details.get(&card.id).and_then(|d| d.pr.as_ref()),
                links: &card.links,
                attached: &card.attached,
                info: &card.link_info,
            })
            .collect();
        pick(&sessions)
    }

    /// Ctrl+. y and the activity bar: every session's pull requests, in the Pull requests tab
    /// of the session on screen.
    pub(super) fn show_all_prs(&mut self) -> iced::Task<Message> {
        let Some(id) = self.focused().map(String::from) else {
            self.set_notice("Abrí una sesión para ver los pull requests");
            return iced::Task::none();
        };
        self.prs_filter.all = true;
        self.set_view(&id, View::PullRequests)
    }

    /// The header button of the task's pull requests, with how many there are; it opens the
    /// session's Pull requests tab.
    pub(super) fn prs_button(&self, session: &str, _pane: Pane) -> Element<'_, Message> {
        let p = &self.palette;
        let prs = self.task_prs_of(session);
        let open = self.view_of(session) == View::PullRequests;
        let waiting = prs.iter().filter(|pr| matches!(pr.state.as_deref(), Some("open" | "draft")));
        let tint = color(match open {
            true => p.accent.default,
            false if prs.is_empty() => p.text.tertiary,
            false => p.text.secondary,
        });
        let mut face = row![icons::icon(Icon::PullRequest, icons::SIZE, tint)]
            .spacing(4)
            .align_y(iced::Alignment::Center);
        if !prs.is_empty() {
            face = face.push(text(prs.len().to_string()).size(ty::SMALL).color(tint));
        }
        let press = button(container(face).center_y(Length::Fill))
            .height(controls::SMALL)
            .padding([0, 6])
            .on_press(Message::ShowPrs(session.to_string()))
            .style(move |_, status| controls::ghost_on(p, open, status));
        let tip = match (prs.len(), waiting.count()) {
            (0, _) => "Pull requests de esta tarea: todavía ninguno".to_string(),
            (n, 0) => format!("Pull requests de esta tarea: {n}"),
            (n, w) => format!("Pull requests de esta tarea: {n}, {w} sin integrar"),
        };
        let press = container(press).id(button_id(session, Group::Prs));
        hover_tip(press, tip_box_owned(tip, p), tooltip::Position::Bottom).into()
    }

    /// The Pull requests tab of `session`: its task's pull requests in one panel per origin,
    /// or every session's in one panel per repository, under the scope and the filters.
    pub(super) fn prs_page(&self, session: &str) -> Element<'_, Message> {
        let p = &self.palette;
        let f = &self.prs_filter;
        let task = self.task_prs_of(session);
        let every = self.all_prs();
        let scope = if f.all { &every } else { &task };
        let title_of = |id: &str| self.card(id).map(|c| c.title).unwrap_or_default();
        let shown: Vec<&TaskPr> =
            scope.iter().filter(|pr| f.keeps(pr, &title_of(pr.origin.session()))).collect();
        let tabs = row![
            chip(format!("Esta tarea · {}", task.len()), !f.all, PrsMsg::All(false), p),
            chip(format!("Todas las sesiones · {}", every.len()), f.all, PrsMsg::All(true), p),
        ]
        .spacing(6);
        let mut page = column![
            row![
                text("Pull requests").font(UI_STRONG).size(ty::HEADING),
                Space::new().width(Length::Fill),
                tabs,
            ]
            .spacing(10)
            .align_y(iced::Alignment::Center),
            self.prs_filters(scope),
        ]
        .spacing(10)
        .width(Length::Fill)
        .max_width(980);
        if scope.is_empty() {
            page = page.push(
                text(EMPTY)
                    .size(ty::BODY)
                    .line_height(ty::READ_LINE)
                    .color(color(p.text.secondary)),
            );
        } else if shown.is_empty() {
            page = page.push(
                text("Ninguno pasa los filtros.").size(ty::BODY).color(color(p.text.secondary)),
            );
        }
        if f.all {
            let mut repos: Vec<&str> = shown.iter().map(|pr| pr.repo.as_str()).collect();
            repos.dedup();
            repos.sort_unstable();
            repos.dedup();
            for repo in repos {
                let group: Vec<&TaskPr> =
                    shown.iter().copied().filter(|pr| pr.repo == repo).collect();
                let head =
                    panel_head(Icon::Folder, repo, None, group.len(), color(p.text.secondary), p);
                let cards = group.into_iter().map(|pr| self.pr_card(session, pr, true));
                page = page.push(section_panel(head, cards, color(p.border.strong), p));
            }
        } else {
            for section in SECTIONS {
                let group: Vec<&TaskPr> = shown
                    .iter()
                    .copied()
                    .filter(|pr| section_of(session, &pr.origin) == section)
                    .collect();
                if group.is_empty() {
                    continue;
                }
                let tint = section.tint(p);
                let head = panel_head(
                    section.icon(),
                    section.title(),
                    Some(section.about()),
                    group.len(),
                    tint,
                    p,
                );
                let others = section == Section::Others;
                let cards = group.into_iter().map(|pr| self.pr_card(session, pr, others));
                page = page.push(section_panel(head, cards, tint, p));
            }
        }
        let body = container(page).padding([16, 24]).width(Length::Fill);
        container(scrollable(container(body).center_x(Length::Fill)).height(Length::Fill))
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| container::Style {
                background: fill(color(p.bg.base)),
                ..Default::default()
            })
            .into()
    }

    /// The filter rows: state and origin chips with how many each keeps, the repositories, and
    /// a search box.
    fn prs_filters<'a>(&'a self, scope: &[TaskPr]) -> Element<'a, Message> {
        let p = &self.palette;
        let f = &self.prs_filter;
        let mut states = row![].spacing(6);
        for state in StateFilter::ALL {
            let n = scope.iter().filter(|pr| state.keeps(pr)).count();
            states = states.push(chip(
                format!("{} · {n}", state.label()),
                f.state == state,
                PrsMsg::State(state),
                p,
            ));
        }
        let mut origins = row![].spacing(6);
        for origin in OriginFilter::ALL {
            origins = origins.push(chip(
                origin.label().into(),
                f.origin == origin,
                PrsMsg::Origin(origin),
                p,
            ));
        }
        let mut repos: Vec<String> = scope.iter().map(|pr| pr.repo.clone()).collect();
        repos.sort_unstable();
        repos.dedup();
        let mut repo_row =
            row![chip("Todos los repositorios".into(), f.repo.is_none(), PrsMsg::Repo(None), p)]
                .spacing(6);
        for repo in repos {
            let on = f.repo.as_deref() == Some(repo.as_str());
            let short = repo.rsplit('/').next().unwrap_or(&repo).to_string();
            repo_row = repo_row.push(chip(short, on, PrsMsg::Repo(Some(repo)), p));
        }
        let search = text_input("Buscar por título, número, autor, rama o sesión", &f.query)
            .on_input(|q| Message::Prs(PrsMsg::Query(q)))
            .size(ty::BODY)
            .padding([6, 10])
            .width(Length::Fill);
        column![
            search,
            row![states, Space::new().width(16), origins].spacing(6).wrap(),
            repo_row.wrap(),
        ]
        .spacing(8)
        .into()
    }

    /// One pull request: state and number, its whole title, then who opened it, between which
    /// branches and how big it is, then when it changed, its review and checks. A click opens
    /// it in the browser; "Ver cambios" shows its branch in Hangar when a session has it.
    fn pr_card<'a>(&'a self, me: &str, pr: &TaskPr, others: bool) -> Element<'a, Message> {
        let p = &self.palette;
        let slug = pr.state.clone().unwrap_or_default();
        let shade = color(match slug.as_str() {
            "merged" => p.pr.merged,
            "closed" => p.pr.closed,
            "draft" => p.pr.draft,
            "open" => p.pr.open,
            _ => p.text.tertiary,
        });
        let known = pr.state.is_some();
        let state = match pr.state.as_deref() {
            Some(s) => crate::context::state_label(s),
            None => "consultando…",
        };
        let icon = match slug.as_str() {
            "merged" => Icon::Commit,
            "closed" => Icon::Failed,
            "draft" => Icon::Clock,
            "open" => Icon::PullRequest,
            _ => Icon::Refresh,
        };
        // Filled with its state's colour, so a list reads by state at a glance.
        let chip = container(
            row![
                icons::icon(icon, ty::MICRO + 2.0, shade),
                text(state).size(ty::SMALL).color(shade)
            ]
            .spacing(4)
            .align_y(iced::Alignment::Center),
        )
        .padding([2, 8])
        .style(move |_| container::Style {
            background: fill(Color { a: 0.16, ..shade }),
            border: Border { color: Color { a: 0.5, ..shade }, width: 1.0, radius: 10.0.into() },
            ..container::Style::default()
        });
        let top = row![
            chip,
            text(format!("{} #{}", pr.repo, pr.number))
                .size(ty::SMALL)
                .color(color(p.text.tertiary)),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center);
        let title: Element<'_, Message> = match &pr.title {
            Some(title) => text(title.clone())
                .size(ty::READ)
                .font(UI_STRONG)
                .color(color(p.text.primary))
                .into(),
            None if !known => {
                text(format!("#{} · GitHub todavía no contestó su título", pr.number))
                    .size(ty::BODY)
                    .color(color(p.text.tertiary))
                    .into()
            }
            None => text(format!("#{}", pr.number))
                .size(ty::READ)
                .font(UI_STRONG)
                .color(color(p.text.primary))
                .into(),
        };
        let mut card = column![top, title].spacing(4);
        let who = who_line(pr);
        if !who.is_empty() {
            card = card.push(text(who).size(ty::SMALL).color(color(p.text.secondary)));
        }
        let mut status = Vec::new();
        if let Some(at) =
            pr.facts.as_ref().and_then(|f| crate::chat::clock::turn_time(&f.updated_at))
        {
            status.push(format!("actualizado {at}"));
        }
        if let Some(checks) = &pr.checks
            && let Some(said) = hangar_core::link_details::checks_label(checks)
        {
            status.push(said);
        }
        if let Some(review) = pr
            .review
            .as_deref()
            .or(pr.facts.as_ref().map(|f| f.review.as_str()))
            .filter(|r| !r.is_empty())
        {
            status.push(crate::context::review_label(review).to_string());
        }
        if others {
            status.push(self.origin_label(me, &pr.origin));
        }
        if !status.is_empty() {
            card =
                card.push(text(status.join(" · ")).size(ty::SMALL).color(color(p.text.tertiary)));
        }
        // A stripe in its state's colour down the left of a raised card.
        let stripe = container(Space::new()).width(3).height(Length::Fill).style(move |_| {
            container::Style { background: fill(shade), ..container::Style::default() }
        });
        let body = row![stripe, container(card).padding([10, 12]).width(Length::Fill)]
            .height(Length::Shrink);
        let link = button(body)
            .padding(0)
            .width(Length::Fill)
            .on_press(Message::OpenUrl(pr.url.clone()))
            .style(move |_, status| {
                let mut style = controls::menu_row(p, true, false, status);
                if style.background.is_none() {
                    style.background = fill(color(p.bg.elevated));
                }
                style.border = Border {
                    color: color(p.border.subtle),
                    width: 1.0,
                    radius: controls::ROW_RADIUS.into(),
                };
                style
            });
        let link = hover_tip(
            link,
            tip_box_owned(format!("Abrir en el navegador: {}", pr.url), p),
            tooltip::Position::Bottom,
        );
        let mut line = row![link].spacing(6).align_y(iced::Alignment::Center);
        if let Origin::Branch { session } = &pr.origin {
            let changes = controls::labelled(
                controls::with_icon(
                    Icon::Diff,
                    color(p.text.secondary),
                    text("Ver cambios").size(ty::SMALL),
                ),
                controls::Kind::Ghost,
                controls::SMALL,
                Some(Message::PrChanges(session.clone())),
                p,
            );
            line = line.push(hover_tip(
                changes,
                tip_box("Su rama entera en Hangar, como en el pull request", p),
                tooltip::Position::Bottom,
            ));
        }
        line.into()
    }

    /// Where a pull request comes from, as its row says it.
    fn origin_label(&self, me: &str, origin: &Origin) -> String {
        let other = |id: &str| self.card(id).map(|c| c.title).unwrap_or_else(|| id.to_string());
        match origin {
            Origin::Branch { session } if session == me => "esta rama".to_string(),
            Origin::Branch { session } => format!("rama de «{}»", other(session)),
            Origin::Created { session } if session == me => "abierto en esta sesión".to_string(),
            Origin::Created { session } => format!("abierto en «{}»", other(session)),
            Origin::Mentioned { session } if session == me => "nombrado en la conversación".into(),
            Origin::Mentioned { session } => format!("nombrado en «{}»", other(session)),
        }
    }
}

/// One toggle of the tab's scope or filters.
fn chip<'a>(label: String, on: bool, msg: PrsMsg, p: &'a Palette) -> Element<'a, Message> {
    let tint = color(match on {
        true => p.accent.default,
        false => p.text.secondary,
    });
    button(text(label).size(ty::SMALL).color(tint))
        .padding([3, 10])
        .on_press(Message::Prs(msg))
        .style(move |_, status| {
            let mut style = controls::ghost_on(p, on, status);
            style.border = Border {
                color: match on {
                    true => tint,
                    false => color(p.border.default),
                },
                width: 1.0,
                radius: 12.0.into(),
            };
            style
        })
        .into()
}

/// A panel's heading: its icon in the panel's colour, its title, how many it holds and, when
/// given, one line on what it holds.
fn panel_head<'a>(
    icon: Icon,
    title: &str,
    about: Option<&'static str>,
    count: usize,
    tint: Color,
    p: &'a Palette,
) -> Element<'a, Message> {
    let line = row![
        icons::icon(icon, icons::SIZE, tint),
        text(title.to_string()).font(UI_STRONG).size(ty::BODY).color(color(p.text.primary)),
        container(text(count.to_string()).size(ty::MICRO).color(tint)).padding([1, 7]).style(
            move |_| container::Style {
                border: Border { color: tint, width: 1.0, radius: 9.0.into() },
                ..container::Style::default()
            }
        ),
    ]
    .spacing(8)
    .align_y(iced::Alignment::Center);
    let mut head = column![line].spacing(2);
    if let Some(about) = about {
        head = head.push(text(about).size(ty::SMALL).color(color(p.text.tertiary)));
    }
    container(head).padding([10, 14]).into()
}

/// A section as its own panel: a bar in its colour down the left, its heading, then its pull
/// requests, so two sections never read as one list.
fn section_panel<'a>(
    head: Element<'a, Message>,
    cards: impl Iterator<Item = Element<'a, Message>>,
    tint: Color,
    p: &'a Palette,
) -> Element<'a, Message> {
    let mut body = column![head].spacing(8);
    for card in cards {
        body = body.push(card);
    }
    let bar = container(Space::new())
        .width(3)
        .height(Length::Fill)
        .style(move |_| container::Style { background: fill(tint), ..container::Style::default() });
    let inner = row![
        bar,
        container(body.padding(iced::Padding { right: 6.0, bottom: 8.0, ..iced::Padding::ZERO }))
            .width(Length::Fill)
    ]
    .height(Length::Shrink);
    container(inner)
        .width(Length::Fill)
        .clip(true)
        .style(move |_| container::Style {
            background: fill(color(p.bg.panel)),
            border: Border {
                color: color(p.border.subtle),
                width: 1.0,
                radius: controls::ROW_RADIUS.into(),
            },
            ..container::Style::default()
        })
        .into()
}
