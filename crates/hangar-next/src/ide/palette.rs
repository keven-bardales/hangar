//! Quick open (Ctrl+P) and the command palette (F1), one box as in VS Code: what was typed
//! decides what it lists. Plain text lists files, `>` commands, `:` a line of the open file,
//! `@` the open file's symbols and `#` symbols anywhere in the worktree.

use hangar_editor::keymap::Command;
use hangar_proto::code::ReviewBase;

/// What the code view can be asked to do, from a key or the palette.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cmd {
    QuickOpen,
    Palette,
    Explorer,
    Search,
    Commits,
    /// The session's artifacts and documents, as a tab of the pane.
    Artifacts,
    /// The pull requests of the session's task, as a tab of the pane.
    PullRequests,
    /// Ctrl+Shift+V: the open Markdown or HTML file formatted.
    Preview,
    Review(ReviewBase),
    CloseTab,
    NextTab,
    PreviousTab,
    Terminal,
    Minimap,
    Whitespace,
    /// `#` in the box: a symbol anywhere in the worktree.
    WorkspaceSymbols,
    /// Ctrl+B: hides the side panel, or shows it again at the width it had.
    ToggleSide,
    /// A command of the open editor.
    Editor(Command),
}

/// One command of the palette: its words, its key and what it does.
pub struct Entry {
    pub label: &'static str,
    pub keys: &'static str,
    pub cmd: Cmd,
}

fn entry(label: &'static str, keys: &'static str, cmd: Cmd) -> Entry {
    Entry { label, keys, cmd }
}

/// Every command, in the order the palette lists them before anything is typed.
pub fn entries() -> Vec<Entry> {
    use Command as C;
    vec![
        entry("Ir al archivo…", "Ctrl+P", Cmd::QuickOpen),
        entry("Ir a la definición", "F12", Cmd::Editor(C::Definition)),
        entry("Ver la definición aquí (peek)", "Alt+F12", Cmd::Editor(C::PeekDefinition)),
        entry("Ir a las implementaciones", "Ctrl+F12", Cmd::Editor(C::Implementations)),
        entry("Buscar todas las referencias", "Shift+F12", Cmd::Editor(C::References)),
        entry("Renombrar símbolo", "F2", Cmd::Editor(C::Rename)),
        entry("Ir a un símbolo del archivo…", "Ctrl+Shift+O", Cmd::Editor(C::Outline)),
        entry("Ir a un símbolo del proyecto…", "Ctrl+T", Cmd::WorkspaceSymbols),
        entry("Mostrar la información del símbolo", "Ctrl+K Ctrl+I", Cmd::Editor(C::ShowHover)),
        entry("Ir a la línea…", "Ctrl+G", Cmd::Editor(C::GoToLine)),
        entry("Volver", "Alt+Izquierda", Cmd::Editor(C::Back)),
        entry("Adelante", "Alt+Derecha", Cmd::Editor(C::Forward)),
        entry("Buscar en el archivo", "Ctrl+F", Cmd::Editor(C::Find)),
        entry("Reemplazar en el archivo", "Ctrl+H", Cmd::Editor(C::Replace)),
        entry("Buscar en la carpeta", "Ctrl+Shift+F", Cmd::Search),
        entry("Guardar", "Ctrl+S", Cmd::Editor(C::Save)),
        entry("Deshacer", "Ctrl+Z", Cmd::Editor(C::Undo)),
        entry("Rehacer", "Ctrl+Y", Cmd::Editor(C::Redo)),
        entry("Seleccionar la siguiente coincidencia", "Ctrl+D", Cmd::Editor(C::NextOccurrence)),
        entry(
            "Seleccionar todas las coincidencias",
            "Ctrl+Shift+L",
            Cmd::Editor(C::AllOccurrences),
        ),
        entry("Comentar la línea", "Ctrl+/", Cmd::Editor(C::ToggleComment)),
        entry("Plegar", "Ctrl+Shift+[", Cmd::Editor(C::Fold)),
        entry("Desplegar", "Ctrl+Shift+]", Cmd::Editor(C::Unfold)),
        entry("Plegar todo", "Ctrl+K Ctrl+0", Cmd::Editor(C::FoldAll)),
        entry("Desplegar todo", "Ctrl+K Ctrl+J", Cmd::Editor(C::UnfoldAll)),
        entry("Ajuste de línea", "Alt+Z", Cmd::Editor(C::ToggleWrap)),
        entry("Minimapa", "", Cmd::Minimap),
        entry("Mostrar los espacios", "", Cmd::Whitespace),
        entry("Explorador", "Ctrl+Shift+E", Cmd::Explorer),
        entry("Mostrar u ocultar el panel lateral", "Ctrl+B", Cmd::ToggleSide),
        entry("Revisión: esta sesión", "Ctrl+Shift+G", Cmd::Review(ReviewBase::Session)),
        entry("Revisión: sin commitear", "", Cmd::Review(ReviewBase::Uncommitted)),
        entry("Revisión: la rama", "", Cmd::Review(ReviewBase::Branch)),
        entry("Commits", "", Cmd::Commits),
        entry("Artifacts y documentos de la sesión", "", Cmd::Artifacts),
        entry("Pull requests de esta tarea", "", Cmd::PullRequests),
        entry("Vista previa de Markdown o HTML", "Ctrl+Shift+V", Cmd::Preview),
        entry("Cerrar la pestaña", "Ctrl+W", Cmd::CloseTab),
        entry("Pestaña siguiente", "Ctrl+Tab", Cmd::NextTab),
        entry("Pestaña anterior", "Ctrl+Shift+Tab", Cmd::PreviousTab),
        entry("Volver al modo anterior", "Ctrl+`", Cmd::Terminal),
    ]
}

/// What the box lists for what was typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mode<'a> {
    Files(&'a str),
    Commands(&'a str),
    Line(&'a str),
    Symbols(&'a str),
    Workspace(&'a str),
}

pub fn mode(text: &str) -> Mode<'_> {
    if let Some(rest) = text.strip_prefix('>') {
        Mode::Commands(rest.trim_start())
    } else if let Some(rest) = text.strip_prefix(':') {
        Mode::Line(rest.trim())
    } else if let Some(rest) = text.strip_prefix('@') {
        Mode::Symbols(rest)
    } else if let Some(rest) = text.strip_prefix('#') {
        Mode::Workspace(rest.trim())
    } else {
        Mode::Files(text.trim())
    }
}

/// How well `needle` matches `hay`, higher is better: every letter of the needle must appear
/// in order (case aside). Letters in a row, at the start or after a space, `/`, `_` or `.`
/// count more, so "rev ses" finds "Revisión: esta sesión" and "def" "Ir a la definición".
pub fn fuzzy(needle: &str, hay: &str) -> Option<i32> {
    let needle: Vec<char> =
        needle.chars().filter(|c| !c.is_whitespace()).flat_map(char::to_lowercase).collect();
    if needle.is_empty() {
        return Some(0);
    }
    let hay: Vec<char> = hay.chars().flat_map(char::to_lowercase).collect();
    let mut score = 0;
    let mut at = 0;
    let mut last: Option<usize> = None;
    for c in needle {
        let found = (at..hay.len()).find(|&i| fold(hay[i]) == fold(c))?;
        score += 1;
        if last.is_some_and(|l| l + 1 == found) {
            score += 5;
        }
        if found == 0 || matches!(hay[found - 1], ' ' | '/' | '_' | '.' | '-' | ':') {
            score += 3;
        }
        last = Some(found);
        at = found + 1;
    }
    Some(score - (hay.len() as i32) / 16)
}

/// Accented letters match their plain ones, so "revision" finds "Revisión".
fn fold(c: char) -> char {
    match c {
        'á' => 'a',
        'é' => 'e',
        'í' => 'i',
        'ó' => 'o',
        'ú' | 'ü' => 'u',
        'ñ' => 'n',
        other => other,
    }
}

/// The palette's commands that match, best first; ties keep the list's order.
pub fn commands(filter: &str) -> Vec<Entry> {
    let mut scored: Vec<(i32, usize, Entry)> = entries()
        .into_iter()
        .enumerate()
        .filter_map(|(i, e)| fuzzy(filter, e.label).map(|s| (s, i, e)))
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.into_iter().map(|(_, _, e)| e).collect()
}

/// `:42` or `:42:7` as a zero-based line and column.
pub fn line_target(text: &str) -> Option<(usize, usize)> {
    let mut parts = text.split(':');
    let line: usize = parts.next()?.trim().parse().ok()?;
    let col: usize = parts.next().and_then(|c| c.trim().parse().ok()).unwrap_or(1);
    Some((line.saturating_sub(1), col.saturating_sub(1)))
}

/// The recent list quick open sends: `path` first, no repeats, at most 50.
pub fn remember(recent: &mut Vec<String>, path: String) {
    recent.retain(|p| *p != path);
    recent.insert(0, path);
    recent.truncate(50);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_character_picks_what_the_box_lists() {
        assert_eq!(mode("cart"), Mode::Files("cart"));
        assert_eq!(mode("> defin"), Mode::Commands("defin"));
        assert_eq!(mode(":42"), Mode::Line("42"));
        assert_eq!(mode("@total"), Mode::Symbols("total"));
        assert_eq!(mode("# Cart"), Mode::Workspace("Cart"));
    }

    #[test]
    fn commands_match_by_letters_in_order_ignoring_case_and_accents() {
        let labels: Vec<&str> = commands("revision ses").iter().map(|e| e.label).collect();
        assert_eq!(labels.first(), Some(&"Revisión: esta sesión"));
        let labels: Vec<&str> = commands("impl").iter().map(|e| e.label).collect();
        assert_eq!(labels.first(), Some(&"Ir a las implementaciones"));
        assert!(commands("zzqx").is_empty());
        assert_eq!(commands("").len(), entries().len());
    }

    #[test]
    fn f1_lists_definition_peek_references_implementations_and_folder_search() {
        let all: Vec<Cmd> = entries().into_iter().map(|e| e.cmd).collect();
        for wanted in [
            Cmd::Editor(Command::Definition),
            Cmd::Editor(Command::PeekDefinition),
            Cmd::Editor(Command::References),
            Cmd::Editor(Command::Implementations),
            Cmd::Search,
            Cmd::Review(ReviewBase::Session),
        ] {
            assert!(all.contains(&wanted), "{wanted:?} is missing from the palette");
        }
    }

    #[test]
    fn a_line_target_counts_from_one_like_the_status_bar() {
        assert_eq!(line_target("42"), Some((41, 0)));
        assert_eq!(line_target("10:5"), Some((9, 4)));
        assert_eq!(line_target("x"), None);
    }

    #[test]
    fn recent_files_move_to_the_front_without_repeats() {
        let mut recent = vec!["a.rs".to_string(), "b.rs".into()];
        remember(&mut recent, "b.rs".into());
        assert_eq!(recent, ["b.rs", "a.rs"]);
    }
}
