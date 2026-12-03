//! The words and choices of the window's dialogs, built from plain data so they are tested
//! without drawing: the new-session picker, the quick worktree, deleting a worktree, the tab
//! strip's menu and the question before closing agents. The strings are the GTK window's.

use hangar_core::git::Worktree;
use hangar_core::status::State;
use std::path::{Path, PathBuf};

use crate::chat::clock::Civil;

/// A repository with its worktrees, as the slow thread found them.
#[derive(Clone, Debug, PartialEq)]
pub struct Repo {
    pub path: PathBuf,
    pub name: String,
    pub worktrees: Vec<Worktree>,
}

/// One repository in the "Nueva sesión" picker, with the worktrees that match.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PickerGroup {
    pub repo: PathBuf,
    pub name: String,
    /// Each worktree's folder and its row, "<dir>  —  <branch> · principal".
    pub rows: Vec<(PathBuf, String)>,
}

/// Whether a worktree matches what was typed: its project, folder or branch.
pub fn worktree_matches(repo: &str, wt: &Worktree, needle: &str) -> bool {
    let dir = wt.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let branch = wt.branch.clone().unwrap_or_default();
    [repo, &dir, &branch].iter().any(|field| field.to_lowercase().contains(needle))
}

/// "Nueva sesión": every worktree of every repository that matches, by repository. A
/// repository with no match is left out; an empty result reads "Ningún worktree coincide".
pub fn picker(repos: &[Repo], needle: &str) -> Vec<PickerGroup> {
    let needle = needle.trim().to_lowercase();
    repos
        .iter()
        .filter_map(|repo| {
            let rows: Vec<(PathBuf, String)> = repo
                .worktrees
                .iter()
                .filter(|wt| needle.is_empty() || worktree_matches(&repo.name, wt, &needle))
                .map(|wt| {
                    let dir = wt
                        .path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    let branch = wt.branch.clone().unwrap_or_default();
                    let marker = if wt.is_main { " · principal" } else { "" };
                    (wt.path.clone(), format!("{dir}  —  {branch}{marker}"))
                })
                .collect();
            (!rows.is_empty()).then(|| PickerGroup {
                repo: repo.path.clone(),
                name: repo.name.clone(),
                rows,
            })
        })
        .collect()
}

/// "Nuevo worktree": the configured projects whose name holds what was typed.
pub fn projects(repos: &[PathBuf], needle: &str) -> Vec<PathBuf> {
    let needle = needle.trim().to_lowercase();
    repos
        .iter()
        .filter(|repo| {
            needle.is_empty() || hangar_core::git::repo_name(repo).to_lowercase().contains(&needle)
        })
        .cloned()
        .collect()
}

/// The branch an empty name becomes: `wt-<month><day>-<hour><minute>` in local time.
pub fn dated_branch(now: Option<Civil>) -> String {
    match now {
        Some(t) => format!("wt-{:02}{:02}-{:02}{:02}", t.month, t.day, t.hour, t.minute),
        None => "wt-nuevo".to_string(),
    }
}

/// What "Crear worktree" does with the dialog as it is: the project and the branch, or the
/// error the dialog shows. `None` as the branch means a dated one.
pub fn quick_worktree(
    chosen: Option<&Path>,
    typed: &str,
) -> Result<(PathBuf, Option<String>), &'static str> {
    let repo = chosen.ok_or("Elegí un proyecto")?;
    let typed = typed.trim();
    Ok((repo.to_path_buf(), (!typed.is_empty()).then(|| typed.to_string())))
}

/// Why "Borrar el worktree…" cannot go on for this folder, said in a warning instead.
pub fn delete_refusal(known_repo: bool, is_main: bool) -> Option<&'static str> {
    if !known_repo {
        return Some(
            "Esta carpeta no está en ningún repo conocido, así que no sé desde dónde borrarla.",
        );
    }
    is_main.then_some(
        "Ese es el checkout principal del repo, no un worktree, así que no se borra desde acá.\n\n\
         Si lo que querés es sacar la sesión de la lista, usá \"Cerrar esta sesión\" o la × de la tarjeta.",
    )
}

/// The question before deleting a worktree: project, branch, folder and how many sessions go.
pub fn delete_question(project: &str, branch: &str, folder: &Path, sessions: usize) -> String {
    format!(
        "¿Borrar este worktree?\n\nProyecto: {project}\nRama: {branch}\nCarpeta: {}\n\nSe cierran {sessions} sesión(es) abiertas ahí.\nLa rama no se borra, solo la carpeta de trabajo.",
        folder.display()
    )
}

/// The bulk entries of a tab's right-click menu, after "Cerrar": each label with the tabs it
/// closes. "Cerrar las demás" and "Cerrar las de la derecha" only when there are any.
pub fn tab_menu(order: &[String], at: usize) -> Vec<(String, Vec<String>)> {
    let Some(this) = order.get(at) else { return Vec::new() };
    let others: Vec<String> = order.iter().filter(|t| *t != this).cloned().collect();
    let right: Vec<String> = order.iter().skip(at + 1).cloned().collect();
    let mut items = Vec::new();
    if !others.is_empty() {
        items.push((format!("Cerrar las demás ({})", others.len()), others));
    }
    if !right.is_empty() {
        items.push((format!("Cerrar las de la derecha ({})", right.len()), right));
    }
    items.push((format!("Cerrar todas ({})", order.len()), order.to_vec()));
    items
}

/// The question before a bulk close takes agents: every tab in this client is a terminal,
/// so it always asks, and "Solo las vistas" is never offered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentsQuestion {
    pub question: String,
    pub detail: String,
    pub everything: String,
}

pub fn closing_agents(names: &[String]) -> AgentsQuestion {
    let n = names.len();
    AgentsQuestion {
        question: match n {
            1 => "¿Cerrar también el agente?".to_string(),
            n => format!("¿Cerrar también los {n} agentes?"),
        },
        detail: format!(
            "Cerrar la pestaña de un agente termina su Claude Code: {}.",
            names.join(", ")
        ),
        everything: match n {
            1 => "Cerrar todo, el agente incluido".to_string(),
            n => format!("Cerrar todo, los {n} agentes incluidos"),
        },
    }
}

/// "Marcar como": each of the four states, and whether it can be chosen; the state the
/// session is in already cannot.
pub fn mark_states(current: State) -> [(State, bool); 4] {
    [State::Working, State::NeedsYou, State::Done, State::Paused].map(|s| (s, s != current))
}

/// The "☕" switch's tooltip while it is off.
pub const LID_OFF_TIP: &str = "Seguir trabajando con la tapa cerrada: la laptop no se suspende \
     mientras esté prendido. Se apaga solo al cerrar Hangar.";
/// The switch's tooltip while it is on.
#[cfg(not(windows))]
pub const LID_ON_TIP: &str = "Prendido: cerrar la tapa no suspende la laptop. Clic para apagarlo.";
#[cfg(windows)]
pub const LID_ON_TIP: &str = "Prendido: la laptop no se suspende por inactividad. Cerrar la tapa sí \
     la suspende, salvo que en Opciones de energía elijas \"No hacer nada\".";

/// The switch's tooltip after turning it on failed.
pub fn lid_error_tip(error: &str) -> String {
    format!("No se pudo activar: {error}")
}

/// What the "+" of a tab strip opens in that worktree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewTab {
    /// One of [`agents`], by its place; 0 is Claude Code, the config's command.
    Agent(usize),
    /// A shell with no agent in it.
    Shell,
}

/// The agents the menu always offers, as it did before agents became data.
const ALWAYS_OFFERED: [&str; 4] = ["claude", "codex", "gemini", "opencode"];

/// The agents the "+" menu offers, with the name it shows and what hangard runs (empty for
/// the config's own command): Claude Code first, the agents it always offered, then any other
/// built-in agent `installed` finds.
pub fn menu_agents(installed: impl Fn(&str) -> bool) -> Vec<(String, String)> {
    hangar_core::agent::Registry::builtin()
        .all()
        .iter()
        .filter(|p| ALWAYS_OFFERED.contains(&p.id.as_str()) || installed(&p.program))
        .map(|p| {
            let run = if p.id == "claude" { String::new() } else { p.id.clone() };
            (p.name.clone(), run)
        })
        .collect()
}

/// [`menu_agents`] for this machine, looked up in `PATH` once.
pub fn agents() -> &'static [(String, String)] {
    static AGENTS: std::sync::OnceLock<Vec<(String, String)>> = std::sync::OnceLock::new();
    AGENTS.get_or_init(|| menu_agents(hangar_core::agent::installed))
}

/// What hangard runs for a tab.
pub fn run_for(what: NewTab) -> hangar_client::Run {
    match what {
        NewTab::Agent(0) => hangar_client::Run::Configured,
        NewTab::Agent(at) => match agents().get(at) {
            Some((_, command)) => hangar_client::Run::Agent(command.to_string()),
            None => hangar_client::Run::Configured,
        },
        NewTab::Shell => hangar_client::Run::Shell,
    }
}

/// The "+" menu's entries, in order: "Agente nuevo" with each agent, then "Terminal vacía".
pub fn new_tab_choices() -> Vec<(NewTab, String)> {
    let agents = agents()
        .iter()
        .enumerate()
        .map(|(at, (name, _))| (NewTab::Agent(at), format!("Agente nuevo · {name}")));
    agents.chain([(NewTab::Shell, "Terminal vacía".to_string())]).collect()
}

/// The free chats with no session open, newest name order, as Ctrl+K lists them: the title,
/// "chats · retomar la conversación", and the folder.
pub fn closed_chats(all: &[PathBuf], open: &[PathBuf]) -> Vec<(String, String, PathBuf)> {
    all.iter()
        .filter(|chat| !open.contains(chat))
        .map(|chat| {
            let slug =
                chat.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let hint = format!("{} · retomar la conversación", hangar_core::chats::GROUP);
            (hangar_core::chats::title(&slug), hint, chat.clone())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wt(path: &str, branch: Option<&str>, is_main: bool) -> Worktree {
        Worktree { path: PathBuf::from(path), branch: branch.map(String::from), is_main }
    }

    fn repos() -> Vec<Repo> {
        vec![
            Repo {
                path: PathBuf::from("/c/hangar"),
                name: "hangar".into(),
                worktrees: vec![
                    wt("/c/hangar", Some("main"), true),
                    wt("/w/hangar/daemon", Some("alex/session-daemon"), false),
                ],
            },
            Repo {
                path: PathBuf::from("/c/runway"),
                name: "runway".into(),
                worktrees: vec![wt("/w/runway/ED-1965", None, false)],
            },
        ]
    }

    #[test]
    fn the_picker_lists_every_worktree_and_filters_by_project_folder_or_branch() {
        let all = picker(&repos(), "");
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].rows[0].1, "hangar  —  main · principal");
        assert_eq!(all[0].rows[1].1, "daemon  —  alex/session-daemon");
        assert_eq!(all[1].rows[0].1, "ED-1965  —  ");
        let by_branch = picker(&repos(), "SESSION");
        assert_eq!(by_branch.len(), 1);
        assert_eq!(by_branch[0].rows.len(), 1);
        assert_eq!(picker(&repos(), "ed-19")[0].name, "runway");
        assert_eq!(picker(&repos(), "runway")[0].rows.len(), 1);
        assert!(picker(&repos(), "nada").is_empty());
    }

    #[test]
    fn the_quick_worktree_needs_a_project_and_takes_an_optional_branch() {
        assert_eq!(quick_worktree(None, "ED-1"), Err("Elegí un proyecto"));
        let repo = Path::new("/c/hangar");
        assert_eq!(quick_worktree(Some(repo), "  "), Ok((repo.to_path_buf(), None)));
        assert_eq!(
            quick_worktree(Some(repo), " ED-1965 "),
            Ok((repo.to_path_buf(), Some("ED-1965".into())))
        );
        let at = Civil { year: 2026, month: 11, day: 8, hour: 9, minute: 5 };
        assert_eq!(dated_branch(Some(at)), "wt-1108-0905");
        assert_eq!(dated_branch(None), "wt-nuevo");
        let list = vec![PathBuf::from("/c/hangar"), PathBuf::from("/c/runway")];
        assert_eq!(projects(&list, "RUN"), vec![PathBuf::from("/c/runway")]);
        assert_eq!(projects(&list, "").len(), 2);
    }

    #[test]
    fn deleting_a_worktree_names_what_goes_and_refuses_the_main_checkout() {
        let question = delete_question("hangar", "alex/x", Path::new("/w/hangar/x"), 2);
        assert!(question.starts_with("¿Borrar este worktree?\n\nProyecto: hangar\nRama: alex/x"));
        assert!(question.contains("Se cierran 2 sesión(es) abiertas ahí."));
        assert!(question.ends_with("La rama no se borra, solo la carpeta de trabajo."));
        assert!(delete_refusal(false, false).unwrap().contains("ningún repo conocido"));
        assert!(delete_refusal(true, true).unwrap().starts_with("Ese es el checkout principal"));
        assert_eq!(delete_refusal(true, false), None);
    }

    #[test]
    fn the_tab_menu_offers_only_what_exists_and_counts_it() {
        let order: Vec<String> = ["a", "b", "c"].iter().map(|s| s.to_string()).collect();
        let labels = |at| tab_menu(&order, at).into_iter().map(|(l, _)| l).collect::<Vec<_>>();
        assert_eq!(
            labels(0),
            ["Cerrar las demás (2)", "Cerrar las de la derecha (2)", "Cerrar todas (3)"]
        );
        assert_eq!(labels(2), ["Cerrar las demás (2)", "Cerrar todas (3)"]);
        assert_eq!(tab_menu(&order, 1)[1].1, ["c"]);
        let one = vec!["a".to_string()];
        assert_eq!(tab_menu(&one, 0).len(), 1);
        assert!(tab_menu(&one, 4).is_empty());
    }

    #[test]
    fn closing_agents_asks_with_their_names_and_counts() {
        let one = closing_agents(&["daemon".into()]);
        assert_eq!(one.question, "¿Cerrar también el agente?");
        assert_eq!(one.everything, "Cerrar todo, el agente incluido");
        assert_eq!(one.detail, "Cerrar la pestaña de un agente termina su Claude Code: daemon.");
        let two = closing_agents(&["a".into(), "b".into()]);
        assert_eq!(two.question, "¿Cerrar también los 2 agentes?");
        assert_eq!(two.everything, "Cerrar todo, los 2 agentes incluidos");
    }

    #[test]
    fn marking_offers_the_four_states_but_the_one_it_is_in() {
        let marks = mark_states(State::Paused);
        let order: Vec<State> = marks.iter().map(|(s, _)| *s).collect();
        assert_eq!(order, [State::Working, State::NeedsYou, State::Done, State::Paused]);
        assert_eq!(marks.iter().filter(|(_, on)| *on).count(), 3);
        assert!(!marks[3].1);
        assert!(mark_states(State::Working)[3].1, "a working session can be paused");
    }

    #[test]
    fn the_plus_menu_offers_every_agent_then_an_empty_terminal() {
        let choices = new_tab_choices();
        assert_eq!(choices[0], (NewTab::Agent(0), "Agente nuevo · Claude Code".to_string()));
        assert_eq!(choices.len(), agents().len() + 1);
        assert_eq!(choices.last(), Some(&(NewTab::Shell, "Terminal vacía".to_string())));
        assert_eq!(run_for(NewTab::Agent(0)), hangar_client::Run::Configured);
        assert_eq!(run_for(NewTab::Agent(1)), hangar_client::Run::Agent("codex".into()));
        assert_eq!(run_for(NewTab::Shell), hangar_client::Run::Shell);
        assert!(LID_OFF_TIP.starts_with("Seguir trabajando con la tapa cerrada"));
        assert_eq!(lid_error_tip("x"), "No se pudo activar: x");
    }

    #[test]
    fn the_plus_menu_adds_an_installed_agent_after_the_ones_it_always_offered() {
        let names =
            |agents: Vec<(String, String)>| agents.into_iter().map(|a| a.1).collect::<Vec<_>>();
        assert_eq!(names(menu_agents(|_| false)), ["", "codex", "gemini", "opencode"]);
        let with_aider = names(menu_agents(|program| program == "aider"));
        assert_eq!(with_aider, ["", "codex", "gemini", "opencode", "aider"]);
    }

    #[test]
    fn closed_chats_leave_out_the_open_ones() {
        let all = vec![PathBuf::from("/h/chats/plan-viaje"), PathBuf::from("/h/chats/notas")];
        let closed = closed_chats(&all, &[PathBuf::from("/h/chats/notas")]);
        assert_eq!(
            closed,
            vec![(
                "plan viaje".to_string(),
                "chats · retomar la conversación".to_string(),
                PathBuf::from("/h/chats/plan-viaje")
            )]
        );
    }
}
