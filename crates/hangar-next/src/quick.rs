//! Ctrl+K: one box over sessions, saved views, worktrees and actions, ranked by
//! `hangar_core::palette`, with recent sessions first and, on `Tab`, the actions of the
//! highlighted session (`docs/client-improvements.md` item 8).

use hangar_core::palette::{self, Item, Kind};
use hangar_core::session_links::{self, LinkInfo};

use crate::cards::Card;
use crate::keymap::Action;

/// How many results the box lists.
pub const LIMIT: usize = 12;

/// The actions that take no session, as the GTK palette names them. `None` is one this client
/// cannot carry out yet; it is listed dimmed so nothing of today's list goes missing.
pub const ACTIONS: &[(&str, &str, Option<Action>)] = &[
    ("Bandeja", "responder las que esperan, una tras otra", Some(Action::Bandeja)),
    ("Mientras no estabas", "lo que cambió", Some(Action::WhileAway)),
    ("Lista de sesiones", "moverse con j y k", Some(Action::SessionList)),
    ("Nueva sesión", "Ctrl+Shift+T", Some(Action::NewSession)),
    ("Nuevo worktree", "Ctrl+Shift+N", Some(Action::NewWorktree)),
    ("Nuevo chat libre", "en la carpeta de chats", Some(Action::NewChat)),
    ("Abrir un archivo", "F1 o Ctrl+Shift+O; en el código, Ctrl+P", Some(Action::OpenFile)),
    ("Buscar en los archivos", "Ctrl+. b", Some(Action::SearchFiles)),
    ("Cambios sin guardar", "Ctrl+Shift+D", Some(Action::Changes)),
    ("Commits de la rama", "Ctrl+Shift+L", Some(Action::Commits)),
    (
        "Artifacts de esta sesión",
        "y sus documentos Markdown y HTML · Ctrl+. a",
        Some(Action::Artifacts),
    ),
    (
        "Todos los pull requests",
        "de todas las sesiones, con filtros · Ctrl+. y",
        Some(Action::AllPrs),
    ),
    ("La rama como pull request", "Ctrl+Shift+K", Some(Action::Branch)),
    ("Árbol de archivos", "Ctrl+Shift+B", Some(Action::Tree)),
    ("Modo panel", "Ctrl+Shift+M", Some(Action::PanelMode)),
    ("Barra lateral", "Ctrl+B", Some(Action::ToggleSidebar)),
    ("Quitar la vista y limpiar los filtros", "Ctrl+Shift+X", Some(Action::ClearFilters)),
    ("Filtrar por proyecto", "ver solo uno, o varios con Tab", Some(Action::FilterProjects)),
    ("Abrir panel de filtros", "Opciones, con el teclado", Some(Action::Filters)),
    ("Notificaciones", "Ctrl+Shift+I", Some(Action::Notifications)),
    ("Ir a la sesión que te necesita", "Ctrl+Shift+A", Some(Action::GoNeeds)),
    ("Modo atención", "Ctrl+Shift+Y", Some(Action::AttentionMode)),
    ("Conversación de la sesión", "Ctrl+Shift+H", Some(Action::Conversation)),
    ("Seguir trabajando con la tapa cerrada", "barra de arriba", Some(Action::LidSwitch)),
    (
        "Abrir al lado",
        "la pestaña en pantalla, en el otro panel · Ctrl+. w o",
        Some(Action::OpenBeside),
    ),
    ("Corridas", "tests y builds de los agentes, su memoria · Ctrl+. x", Some(Action::Runs)),
    ("Conectar teléfono", "QR, Tailscale y teléfonos conectados", Some(Action::Phone)),
    ("Ajustes", "tema, fuente, agentes, carpetas · Ctrl+,", Some(Action::Settings)),
    (
        "Nueva ventana",
        "otra ventana de Hangar con su propio filtro y su botón en la barra de tareas",
        Some(Action::NewWindow),
    ),
    (
        "Letra de esta ventana",
        "en su ícono y su título; las ventanas con letra abren con Hangar",
        Some(Action::WindowLetter),
    ),
];

/// What a result does when chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    Session(String),
    View(String),
    Worktree(String),
    /// A free chat with no session open, by its folder.
    Chat(String),
    /// An artifact of a session, by the session and its URL: opens the viewer.
    Artifact(String, String),
    /// A Markdown or HTML document of a session, by the session and its path: opens the viewer.
    Document(String, String),
    Action(Option<Action>),
}

/// What `Tab` offers for a session, in this order; `Enter` runs the first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionAction {
    Open,
    OpenInNewPane,
    Pause,
    MarkUnread,
    Rename,
    OpenPr,
    CopyBranch,
    Close,
}

impl SessionAction {
    pub fn label(self, paused: bool) -> &'static str {
        match self {
            SessionAction::Open => "Abrir",
            SessionAction::OpenInNewPane => "Abrir en un panel nuevo",
            SessionAction::Pause if paused => "Reanudar",
            SessionAction::Pause => "Pausar",
            SessionAction::MarkUnread => "Marcar como sin leer o leída",
            SessionAction::Rename => "Renombrar",
            SessionAction::OpenPr => "Abrir el PR",
            SessionAction::CopyBranch => "Copiar la rama",
            SessionAction::Close => "Cerrar",
        }
    }
}

/// The actions for one card: "Abrir el PR" only with a pull request.
pub fn session_actions(card: &Card) -> Vec<SessionAction> {
    use SessionAction::*;
    let mut all = vec![Open, OpenInNewPane, Pause, MarkUnread, Rename];
    if card.pr.is_some() {
        all.push(OpenPr);
    }
    all.extend([CopyBranch, Close]);
    all
}

/// Every entry, in the order an empty box shows them: sessions seen most recently first, then
/// the rest in sidebar order, saved views, worktrees, closed free chats, actions.
pub fn items(
    cards: &[Card],
    recent: &[String],
    views: &[String],
    worktrees: &[(String, String, String)],
    chats: &[(String, String, std::path::PathBuf)],
) -> Vec<Item> {
    let mut sessions: Vec<&Card> = cards.iter().collect();
    sessions.sort_by_key(|c| recent.iter().position(|r| *r == c.id).unwrap_or(usize::MAX));
    let mut items: Vec<Item> = sessions
        .into_iter()
        .map(|c| {
            let subtitle = format!("{} · {}", c.project, c.branch_name);
            // Its branch's pull request finds it too, even when the conversation never named it.
            let mut links = c.links.clone();
            links.extend(c.pr.as_ref().map(|pr| pr.url.clone()).filter(|u| !links.contains(u)));
            Item::new(Kind::Session, c.title.clone(), subtitle, format!("s:{}", c.id))
                .with_links(links)
        })
        .collect();
    items.extend(
        views.iter().map(|v| Item::new(Kind::View, v.clone(), "vista guardada", format!("v:{v}"))),
    );
    items.extend(worktrees.iter().map(|(project, branch, path)| {
        let subtitle = format!("{project} · {path}");
        Item::new(Kind::Worktree, branch.clone(), subtitle, format!("w:{path}"))
    }));
    items.extend(chats.iter().map(|(title, hint, folder)| {
        Item::new(Kind::Worktree, title.clone(), hint.clone(), format!("c:{}", folder.display()))
    }));
    items.extend(
        ACTIONS.iter().enumerate().map(|(at, (label, hint, _))| {
            Item::new(Kind::Action, *label, *hint, format!("a:{at}"))
        }),
    );
    // Each titled artifact is a row of its own, after the rest, so its title finds it.
    for c in cards {
        for info in c.link_info.iter().filter(|i| i.source == session_links::SOURCE_ARTIFACT) {
            let Some(label) = session_links::describe(&info.url, &c.link_info) else { continue };
            let subtitle = format!("artifact · {}", c.title);
            let key = format!("r:{}\t{}", c.id, label.url);
            items.push(
                Item::new(Kind::Session, label.name, subtitle, key).with_links(vec![label.url]),
            );
        }
        for doc in session_links::documents(&[], &c.link_info) {
            let Some(path) = doc.file else { continue };
            let subtitle = format!("documento · {} · {}", doc.place, c.title);
            items.push(Item::new(Kind::Session, doc.name, subtitle, format!("d:{}\t{path}", c.id)));
        }
    }
    items
}

/// What a result's key stands for.
pub fn pick(key: &str) -> Option<Pick> {
    let (kind, rest) = key.split_once(':')?;
    Some(match kind {
        "s" => Pick::Session(rest.into()),
        "v" => Pick::View(rest.into()),
        "w" => Pick::Worktree(rest.into()),
        "c" => Pick::Chat(rest.into()),
        "r" => {
            let (session, url) = rest.split_once('\t')?;
            Pick::Artifact(session.into(), url.into())
        }
        "d" => {
            let (session, path) = rest.split_once('\t')?;
            Pick::Document(session.into(), path.into())
        }
        "a" => Pick::Action(ACTIONS.get(rest.parse::<usize>().ok()?)?.2),
        _ => return None,
    })
}

/// The results for what was typed, best first, each with the link that found it when a link
/// did, named with the titles in `info` ("● #4021 · Fix the order total").
pub fn search(items: &[Item], needle: &str, info: &[LinkInfo]) -> Vec<(Item, Option<String>)> {
    palette::search(items, needle, LIMIT)
        .into_iter()
        .map(|item| {
            // An artifact's own row already says what it is.
            let own_row = is_artifact(&item.key);
            let matched = (!own_row)
                .then(|| session_links::matched_label(&item.links, info, needle.trim()))
                .flatten();
            (item.clone(), matched)
        })
        .collect()
}

/// Whether a result is an artifact's own row, which draws the artifact glyph.
pub fn is_artifact(key: &str) -> bool {
    key.starts_with("r:") || key.starts_with("d:")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards;
    use crate::local::Local;
    use hangar_proto::SessionInfo;

    fn card(id: &str, name: &str) -> Card {
        let session = SessionInfo {
            id: id.into(),
            name: name.into(),
            project: "hangar".into(),
            branch: format!("b-{id}"),
            state: "done".into(),
            ..Default::default()
        };
        cards::card(&session, &Local::default(), None)
    }

    #[test]
    fn an_empty_box_puts_recent_sessions_first_then_views_worktrees_and_actions() {
        let cards = vec![card("1", "uno"), card("2", "dos"), card("3", "tres")];
        let recent = vec!["3".to_string(), "1".to_string()];
        let views = vec!["pendientes".to_string()];
        let worktrees = vec![("runway".into(), "fix-login".into(), "/w/fix".into())];
        let chats = vec![(
            "plan viaje".to_string(),
            "chats · retomar la conversación".to_string(),
            std::path::PathBuf::from("/h/chats/plan-viaje"),
        )];
        let items = items(&cards, &recent, &views, &worktrees, &chats);
        let keys: Vec<&str> = items.iter().take(7).map(|i| i.key.as_str()).collect();
        let chat = "c:/h/chats/plan-viaje";
        assert_eq!(keys, ["s:3", "s:1", "s:2", "v:pendientes", "w:/w/fix", chat, "a:0"]);
        assert_eq!(items[0].subtitle, "hangar · b-3");
        assert_eq!(items[5].subtitle, "chats · retomar la conversación");
        assert_eq!(items.len(), 3 + 1 + 1 + 1 + ACTIONS.len());
        let found = search(&items, "", &[]);
        assert_eq!(found.len(), LIMIT);
        assert_eq!(found[0].0.key, "s:3");
    }

    #[test]
    fn typing_ranks_by_the_title_and_a_pasted_link_finds_its_session() {
        let mut linked = card("9", "otra cosa");
        linked.links = vec!["https://github.com/o/r/pull/4021".into()];
        let cards = vec![card("1", "revisar el diff"), linked];
        let items = items(&cards, &[], &[], &[], &[]);
        let found = search(&items, "diff", &[]);
        assert_eq!(found[0].0.key, "s:1");
        let found = search(&items, "#4021", &[]);
        assert_eq!(found[0].0.key, "s:9");
        assert_eq!(found[0].1.as_deref(), Some("● #4021 · o/r"));
        assert_eq!(search(&items, "modo aten", &[])[0].0.title, "Modo atención");
    }

    #[test]
    fn an_artifact_is_found_by_its_title_and_opens_the_viewer() {
        let mut made = card("7", "colores");
        let url = "https://claude.ai/artifact/k6yx".to_string();
        made.links = vec![url.clone()];
        made.link_info = vec![hangar_proto::LinkInfo {
            url: url.clone(),
            title: Some("LaPotra palettes".into()),
            source: session_links::SOURCE_ARTIFACT.into(),
            ..Default::default()
        }];
        let items = items(&[made.clone()], &[], &[], &[], &[]);
        let found = search(&items, "palettes", &made.link_info);
        assert_eq!(found[0].0.title, "LaPotra palettes");
        assert_eq!(found[0].0.subtitle, "artifact · colores");
        assert_eq!(pick(&found[0].0.key), Some(Pick::Artifact("7".into(), url.clone())));
        // The session's own row, found by the artifact's address, names it by its title.
        let by_url = search(&items, &url, &made.link_info);
        let session = by_url.iter().find(|(i, _)| i.key == "s:7").unwrap();
        assert_eq!(session.1.as_deref(), Some("◆ LaPotra palettes"));
    }

    #[test]
    fn keys_turn_back_into_what_to_do() {
        assert_eq!(pick("s:abc"), Some(Pick::Session("abc".into())));
        assert_eq!(pick("v:pendientes"), Some(Pick::View("pendientes".into())));
        assert_eq!(pick("a:0"), Some(Pick::Action(Some(Action::Bandeja))));
        assert_eq!(pick("a:4"), Some(Pick::Action(Some(Action::NewWorktree))));
        assert_eq!(pick("a:6"), Some(Pick::Action(Some(Action::OpenFile))));
        assert_eq!(pick("c:/h/chats/x"), Some(Pick::Chat("/h/chats/x".into())));
        assert_eq!(pick("a:999"), None);
        assert_eq!(pick("nonsense"), None);
    }

    #[test]
    fn a_session_offers_its_pr_only_when_it_has_one() {
        let mut with_pr = card("1", "uno");
        assert!(!session_actions(&with_pr).contains(&SessionAction::OpenPr));
        with_pr.pr = Some(cards::Pr {
            number: 4,
            state: "open".into(),
            label: "abierto".into(),
            url: "u".into(),
            failed: Vec::new(),
        });
        let actions = session_actions(&with_pr);
        assert_eq!(actions[0], SessionAction::Open);
        assert_eq!(actions.len(), 8);
        assert_eq!(SessionAction::Pause.label(true), "Reanudar");
    }
}
