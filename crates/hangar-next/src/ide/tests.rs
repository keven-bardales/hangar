use super::*;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};

use hangar_files::diff::FileDiff;
use hangar_proto::code::ReviewedFile;
use iced::keyboard::key::{Code, Physical};

type Log = Arc<Mutex<Vec<CodeRequest>>>;

/// A daemon that records every request and answers it with `answer`.
fn fake(answer: impl Fn(&CodeRequest) -> CodeReply + Send + Sync + 'static) -> (Ask, Log) {
    let log: Log = Arc::default();
    let seen = log.clone();
    let ask: Ask = Arc::new(move |request| {
        let (tx, rx) = mpsc::channel();
        let _ = tx.send(answer(&request));
        if let Ok(mut l) = seen.lock() {
            l.push(request);
        }
        rx
    });
    (ask, log)
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("hangar-next-ide-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).expect("scratch dir");
    std::fs::write(dir.join("src/cart.ts"), "export const total = 1;\nconst x = total;\n")
        .expect("scratch file");
    std::fs::write(dir.join("src/types.ts"), "export type Money = number;\n").expect("file");
    dir
}

fn ide(dir: &Path) -> (Ide, Log) {
    let (ask, log) = fake(|_| Ok(CodeAnswer::Rows { rows: vec![] }));
    (Ide::new("s1".into(), dir.to_path_buf(), ask, Theme::bundled("dark")), log)
}

fn sent(log: &Log) -> Vec<CodeRequest> {
    log.lock().map(|l| l.clone()).unwrap_or_default()
}

fn row(path: &str, depth: u32, is_dir: bool, expanded: bool) -> TreeRow {
    TreeRow {
        path: path.into(),
        label: path.rsplit('/').next().unwrap_or(path).into(),
        depth,
        is_dir,
        expanded,
        change: None,
        ignored: false,
    }
}

fn press(key: Key, modifiers: Modifiers) -> keyboard::Event {
    keyboard::Event::KeyPressed {
        modified_key: key.clone(),
        key,
        physical_key: Physical::Code(Code::KeyA),
        location: keyboard::Location::Standard,
        modifiers,
        text: None,
        repeat: false,
    }
}

fn ch(c: &str) -> Key {
    Key::Character(c.into())
}

const CTRL: Modifiers = Modifiers::CTRL;

fn ctrl_shift() -> Modifiers {
    Modifiers::CTRL | Modifiers::SHIFT
}

// ---- keys ------------------------------------------------------------------------------

#[test]
fn vs_code_keys_open_quick_open_the_palette_search_and_the_review() {
    assert_eq!(shortcut(&ch("p"), CTRL), Some(Cmd::QuickOpen));
    assert_eq!(shortcut(&Key::Named(Named::F1), Modifiers::empty()), Some(Cmd::Palette));
    assert_eq!(shortcut(&ch("P"), ctrl_shift()), Some(Cmd::Palette));
    assert_eq!(shortcut(&ch("F"), ctrl_shift()), Some(Cmd::Search));
    assert_eq!(shortcut(&ch("E"), ctrl_shift()), Some(Cmd::Explorer));
    assert_eq!(shortcut(&ch("G"), ctrl_shift()), Some(Cmd::Review(ReviewBase::Session)));
    assert_eq!(shortcut(&ch("w"), CTRL), Some(Cmd::CloseTab));
    assert_eq!(shortcut(&ch("`"), CTRL), Some(Cmd::Terminal));
    assert_eq!(shortcut(&Key::Named(Named::Tab), CTRL), Some(Cmd::NextTab));
    assert_eq!(shortcut(&ch("p"), Modifiers::empty()), None);
}

#[test]
fn the_views_keys_never_take_one_the_editor_uses() {
    // Ctrl+Shift+O (outline), Ctrl+F (find) and F12 stay the editor's.
    for (key, mods) in [
        (ch("O"), ctrl_shift()),
        (ch("f"), CTRL),
        (Key::Named(Named::F12), Modifiers::empty()),
        (ch("d"), CTRL),
    ] {
        assert_eq!(shortcut(&key, mods), None, "{key:?} {mods:?}");
    }
    for (key, mods) in [
        (ch("p"), CTRL),
        (Key::Named(Named::F1), Modifiers::empty()),
        (ch("f"), ctrl_shift()),
        (ch("g"), ctrl_shift()),
        (ch("w"), CTRL),
    ] {
        let editor =
            hangar_editor::keymap::command(&key, Physical::Code(Code::KeyA), mods, None, false);
        assert_eq!(editor, None, "the editor also binds {key:?} {mods:?}");
    }
}

#[test]
fn the_tree_moves_with_j_and_k_opens_with_l_and_climbs_with_h() {
    let dir = scratch("tree-keys");
    let (mut ide, log) = ide(&dir);
    ide.rows = vec![row("src", 0, true, true), row("src/cart.ts", 1, false, false)];
    ide.focus = Focus::Side;
    assert!(ide.key(&press(ch("j"), Modifiers::empty())).is_some());
    assert_eq!(ide.row_at, 1);
    let _ = ide.key(&press(ch("l"), Modifiers::empty()));
    assert_eq!(ide.tabs.len(), 1, "l on a file opens it");
    assert_eq!(ide.editor().and_then(Editor::path), Some(dir.join("src/cart.ts").as_path()));
    ide.focus = Focus::Side;
    let _ = ide.key(&press(ch("h"), Modifiers::empty()));
    assert_eq!(ide.row_at, 0, "h on a file goes to its folder");
    let _ = ide.key(&press(ch("h"), Modifiers::empty()));
    let last = sent(&log).into_iter().rev().find_map(|r| match r {
        CodeRequest::Rows { expanded, .. } => Some(expanded),
        _ => None,
    });
    assert_eq!(last, Some(vec![]), "h closes the open folder");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_key_the_editor_has_no_use_for_goes_back_to_the_window() {
    let dir = scratch("up");
    let (mut ide, _) = ide(&dir);
    let _ = ide.open(&dir.join("src/cart.ts"), None);
    let a = Physical::Code(Code::KeyA);
    // Ctrl+B is the window's sidebar; Ctrl+K then Ctrl+0 is the editor's fold-all chord.
    assert!(ide.hand_back(&ch("b"), a, CTRL, None));
    assert!(!ide.hand_back(&ch("k"), a, CTRL, None));
    assert!(!ide.hand_back(&ch("0"), a, CTRL, None));
    assert!(ide.hand_back(&ch("0"), a, CTRL, None), "after the chord, Ctrl+0 is the window's");
    assert!(!ide.hand_back(&ch("x"), a, Modifiers::empty(), Some("x")), "typing stays");
    let _ = std::fs::remove_dir_all(dir);
}

// ---- explorer --------------------------------------------------------------------------

#[test]
fn clicking_a_folder_asks_for_the_rows_with_it_open() {
    let dir = scratch("folder");
    let (mut ide, log) = ide(&dir);
    let _ =
        ide.update(Msg::Rows(0, Ok(CodeAnswer::Rows { rows: vec![row("src", 0, true, false)] })));
    assert!(ide.rows.is_empty(), "an answer to an older request is dropped");
    let _ = ide.start();
    let _ =
        ide.update(Msg::Rows(1, Ok(CodeAnswer::Rows { rows: vec![row("src", 0, true, false)] })));
    assert_eq!(ide.rows.len(), 1);
    let _ = ide.update(Msg::RowClicked(ide.rows[0].path.clone()));
    let rows_requests: Vec<_> = sent(&log)
        .into_iter()
        .filter_map(|r| match r {
            CodeRequest::Rows { expanded, worktree } => Some((expanded, worktree)),
            _ => None,
        })
        .collect();
    assert_eq!(rows_requests.last(), Some(&(vec!["src".to_string()], dir.clone())));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn clicking_a_file_opens_it_in_a_tab_once() {
    let dir = scratch("file");
    let (mut ide, _) = ide(&dir);
    ide.rows = vec![row("src/cart.ts", 0, false, false)];
    let _ = ide.update(Msg::RowClicked(ide.rows[0].path.clone()));
    let _ = ide.update(Msg::RowClicked(ide.rows[0].path.clone()));
    assert_eq!(ide.tabs.len(), 1);
    assert_eq!(ide.focus, Focus::Editor);
    assert_eq!(ide.tabs[0].title(), "cart.ts");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn opening_a_file_opens_the_tree_down_to_it() {
    let dir = scratch("reveal");
    let (mut ide, log) = ide(&dir);
    let _ = ide.open(&dir.join("src/cart.ts"), None);
    let asked = sent(&log).into_iter().rev().find_map(|r| match r {
        CodeRequest::Rows { expanded, .. } => Some(expanded),
        _ => None,
    });
    assert_eq!(asked, Some(vec!["src".to_string()]));
    let rows = vec![row("src", 0, true, true), row("src/cart.ts", 1, false, false)];
    let _ = ide.update(Msg::Rows(1, Ok(CodeAnswer::Rows { rows })));
    assert_eq!(ide.row_at, 1, "the file's row is under the cursor");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_change_on_disk_reads_the_tree_again_and_keeps_watching() {
    let dir = scratch("watch");
    let (mut ide, log) = ide(&dir);
    let _ = ide.start();
    let changed = |generation, paths: Vec<&str>| {
        Ok(CodeAnswer::Changed {
            generation,
            paths: paths.into_iter().map(String::from).collect(),
            git: false,
            everything: false,
        })
    };
    let _ = ide.update(Msg::Changed(changed(4, vec![])));
    let _ = ide.update(Msg::Changed(changed(5, vec!["src/new.ts"])));
    let requests = sent(&log);
    let watches: Vec<_> = requests
        .iter()
        .filter_map(|r| match r {
            CodeRequest::Watch { since, .. } => Some(*since),
            _ => None,
        })
        .collect();
    assert_eq!(watches, [0, 4, 5]);
    let rows = requests.iter().filter(|r| matches!(r, CodeRequest::Rows { .. })).count();
    assert_eq!(rows, 2, "the first answer only sets the generation; the change reloads");
    let _ = std::fs::remove_dir_all(dir);
}

// ---- quick open and the palette ---------------------------------------------------------

#[test]
fn ctrl_p_asks_the_daemon_for_matching_files_with_the_recent_ones() {
    let dir = scratch("quick");
    let (mut ide, log) = ide(&dir);
    let _ = ide.open(&dir.join("src/types.ts"), None);
    let _ = ide.run(Cmd::QuickOpen);
    let _ = ide.update(Msg::QuickInput("cart".into()));
    let last = sent(&log).into_iter().rev().find(|r| matches!(r, CodeRequest::Query { .. }));
    assert_eq!(
        last,
        Some(CodeRequest::Query {
            worktree: dir.clone(),
            text: "cart".into(),
            limit: 50,
            recent: vec!["src/types.ts".into()],
        })
    );
    let seq = ide.quick.as_ref().map(|q| q.seq).unwrap_or_default();
    let files = CodeAnswer::Files { paths: vec!["src/cart.ts".into()], total: 2 };
    let _ = ide.update(Msg::QuickFiles(seq, Ok(files)));
    let _ = ide.key(&press(Key::Named(Named::Enter), Modifiers::empty()));
    assert!(ide.quick.is_none());
    assert_eq!(ide.tabs[ide.active].title(), "cart.ts");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn f1_lists_commands_and_enter_runs_the_highlighted_one() {
    let dir = scratch("palette");
    let (mut ide, _) = ide(&dir);
    let _ = ide.run(Cmd::Palette);
    assert_eq!(ide.quick.as_ref().map(|q| q.text.as_str()), Some(">"));
    let _ = ide.update(Msg::QuickInput(">buscar en la carp".into()));
    let _ = ide.update(Msg::QuickSubmit);
    assert_eq!(ide.side, Some(Side::Search));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_colon_jumps_to_that_line_of_the_open_file() {
    let dir = scratch("line");
    let (mut ide, _) = ide(&dir);
    let _ = ide.open(&dir.join("src/cart.ts"), None);
    let _ = ide.run(Cmd::QuickOpen);
    let _ = ide.update(Msg::QuickInput(":2".into()));
    let _ = ide.update(Msg::QuickSubmit);
    assert_eq!(ide.editor().map(|e| e.location().line), Some(1));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn arrows_move_in_the_box_and_esc_closes_it() {
    let dir = scratch("arrows");
    let (mut ide, _) = ide(&dir);
    let _ = ide.run(Cmd::Palette);
    let _ = ide.key(&press(Key::Named(Named::ArrowDown), Modifiers::empty()));
    let _ = ide.key(&press(Key::Named(Named::ArrowDown), Modifiers::empty()));
    assert_eq!(ide.quick.as_ref().map(|q| q.at), Some(2));
    let _ = ide.key(&press(Key::Named(Named::ArrowUp), Modifiers::empty()));
    assert_eq!(ide.quick.as_ref().map(|q| q.at), Some(1));
    let _ = ide.update(Msg::Escape);
    assert!(ide.quick.is_none());
    let _ = std::fs::remove_dir_all(dir);
}

// ---- search ----------------------------------------------------------------------------

#[test]
fn a_folder_search_keeps_only_the_newest_answer() {
    let dir = scratch("search");
    let (mut ide, _) = ide(&dir);
    let _ = ide.update(Msg::SearchInput("tot".into()));
    let _ = ide.update(Msg::SearchInput("total".into()));
    let hit = |line| Hit { path: dir.join("src/cart.ts"), line, column: 14, text: "total".into() };
    let _ = ide.update(Msg::SearchDone(1, Ok((vec![hit(9)], false))));
    assert!(ide.search.hits.is_empty(), "the answer for 'tot' came late and is dropped");
    let _ = ide.update(Msg::SearchDone(2, Ok((vec![hit(1), hit(2)], false))));
    assert_eq!(ide.search.hits.len(), 2);
    assert!(!ide.search.running);
    let _ = ide.update(Msg::Open(dir.join("src/cart.ts"), Some((1, 10))));
    assert_eq!(ide.editor().map(|e| (e.location().line, e.location().col)), Some((1, 10)));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_search_finds_text_in_the_worktree() {
    let dir = scratch("search-real");
    let query = search::Query { needle: "Money".into(), ..Default::default() };
    match search::run(&dir, &query, 10) {
        Ok(results) => {
            let hits: Vec<Hit> = results.hits.into_iter().map(|h| absolute_hit(&dir, h)).collect();
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].path, dir.join("src/types.ts"));
        }
        // Neither ripgrep nor git on this machine: nothing to check here.
        Err(e) => eprintln!("search unavailable: {e}"),
    }
    let _ = std::fs::remove_dir_all(dir);
}

// ---- review ----------------------------------------------------------------------------

const PATCH: &str = "diff --git a/src/cart.ts b/src/cart.ts
--- a/src/cart.ts
+++ b/src/cart.ts
@@ -1,2 +1,2 @@
-export const total = 0;
+export const total = 1;
 const x = total;
diff --git a/src/types.ts b/src/types.ts
--- a/src/types.ts
+++ b/src/types.ts
@@ -1 +1 @@
-export type Money = string;
+export type Money = number;
";

fn review_answer(viewed_first: bool) -> CodeReply {
    let files: Vec<ReviewedFile> = hangar_files::diff::parse(PATCH)
        .into_iter()
        .enumerate()
        .map(|(i, diff): (usize, FileDiff)| ReviewedFile { diff, viewed: i == 0 && viewed_first })
        .collect();
    Ok(CodeAnswer::Review { base: None, from: ReviewFrom::SessionStart, viewed: 1, files })
}

#[test]
fn ctrl_shift_g_asks_for_this_sessions_review_and_shows_the_viewed_marks() {
    let dir = scratch("review");
    let (mut ide, log) = ide(&dir);
    let _ = ide.key(&press(ch("G"), ctrl_shift()));
    assert_eq!(
        sent(&log).last(),
        Some(&CodeRequest::Review { session: "s1".into(), base: ReviewBase::Session })
    );
    assert_eq!(ide.tabs[ide.active].title(), "Revisión · Esta sesión");
    let _ = ide.update(Msg::Reviewed(ReviewBase::Session, review_answer(true)));
    let Some(Tab::Review(review)) = ide.tabs.get(ide.active) else { panic!("no review tab") };
    let view = review.view.as_ref().expect("the review loaded");
    assert_eq!(view.progress(), (1, 2), "1 / 2 vistos, as the daemon kept them");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn marking_a_file_viewed_tells_the_daemon_for_that_session_and_base() {
    let dir = scratch("viewed");
    let (mut ide, log) = ide(&dir);
    let _ = ide.run(Cmd::Review(ReviewBase::Branch));
    let _ = ide.update(Msg::Reviewed(ReviewBase::Branch, review_answer(false)));
    let _ = ide.update(Msg::Diff(DiffMessage::ToggleViewed(1)));
    assert_eq!(
        sent(&log).last(),
        Some(&CodeRequest::SetViewed {
            session: "s1".into(),
            base: ReviewBase::Branch,
            path: "src/types.ts".into(),
            viewed: true,
        })
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_commit_opens_its_own_review_tab_beside_the_sessions() {
    let dir = scratch("commit");
    let (mut ide, _) = ide(&dir);
    let _ = ide.run(Cmd::Review(ReviewBase::Session));
    let commit = ReviewBase::Commit { sha: "0123456789abcdef".into() };
    let _ = ide.run(Cmd::Review(commit.clone()));
    let _ = ide.run(Cmd::Review(ReviewBase::Session));
    assert_eq!(ide.tabs.len(), 2);
    assert_eq!(ide.tabs[1].title(), "Revisión · commit 01234567");
    assert_eq!(ide.active, 0, "asking again goes back to the open tab");
    let _ = std::fs::remove_dir_all(dir);
}

// ---- language features ------------------------------------------------------------------

#[test]
fn a_definition_in_another_file_opens_it_and_alt_left_comes_back() {
    let dir = scratch("definition");
    let types = dir.join("src/types.ts");
    let target = types.clone();
    let (ask, _) = fake(move |request| match request {
        CodeRequest::Definition { .. } => Ok(CodeAnswer::Places {
            places: vec![hangar_proto::code::Place {
                path: target.clone(),
                span: hangar_proto::code::Span::default(),
            }],
        }),
        _ => Ok(CodeAnswer::Rows { rows: vec![] }),
    });
    let mut ide = Ide::new("s1".into(), dir.clone(), ask, Theme::bundled("dark"));
    let _ = ide.open(&dir.join("src/cart.ts"), Some((1, 11)));
    let _ = ide.run(Cmd::Editor(Command::Definition));
    for _ in 0..200 {
        let _ = ide.update(Msg::Poll);
        if ide.editor().and_then(Editor::path) == Some(types.as_path()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(ide.editor().and_then(Editor::path), Some(types.as_path()));
    let _ = ide.run(Cmd::Editor(Command::Back));
    assert_eq!(ide.editor().and_then(Editor::path), Some(dir.join("src/cart.ts").as_path()));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_rename_edits_open_files_in_place_and_writes_the_others() {
    let dir = scratch("rename");
    let (mut ide, _) = ide(&dir);
    let cart = dir.join("src/cart.ts");
    let _ = ide.open(&cart, None);
    let edit = |line| glue::Edit {
        span: glue::Span {
            start: glue::Point { line, column: 13 },
            end: glue::Point { line, column: 18 },
        },
        text: "sum".into(),
    };
    let files = vec![glue::FileEdits { path: cart.clone(), edits: vec![edit(0)] }];
    let _ = ide.outcomes(vec![Outcome::RenameEdits(files)]);
    let text = ide.editor().map(|e| e.buffer().text()).unwrap_or_default();
    assert!(text.starts_with("export const sum = 1;"), "{text}");
    assert!(ide.editor().is_some_and(Editor::is_dirty), "left unsaved, as VS Code does");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn closing_a_tab_with_unsaved_changes_saves_them_first() {
    let dir = scratch("close");
    let (mut ide, _) = ide(&dir);
    let cart = dir.join("src/cart.ts");
    let _ = ide.open(&cart, None);
    if let Some(Tab::File(e)) = ide.tabs.get_mut(0) {
        e.type_text("x");
    }
    let _ = ide.key(&press(ch("w"), CTRL));
    assert!(ide.tabs.is_empty());
    let saved = std::fs::read_to_string(&cart).unwrap_or_default();
    assert!(saved.starts_with('x'), "{saved}");
    let _ = std::fs::remove_dir_all(dir);
}

// ---- the view, through iced's headless simulator -----------------------------------------

fn palette() -> crate::tokens::Theme {
    let tokens = crate::tokens::Tokens::bundled().expect("tokens");
    tokens.theme(&tokens.default_theme).clone()
}

fn clicks(ide: &Ide, target: &str) -> Vec<Msg> {
    let p = palette();
    let mut ui = iced_test::simulator(view(ide, &p));
    let _ = ui.click(target);
    ui.into_messages().collect()
}

#[test]
fn the_bar_opens_the_panels_the_review_and_the_terminal() {
    let dir = scratch("bar");
    let (ide, _) = ide(&dir);
    assert!(matches!(clicks(&ide, "Buscar")[..], [Msg::ShowSide(Side::Search)]));
    assert!(matches!(clicks(&ide, "Commits")[..], [Msg::Run(Cmd::Commits)]));
    assert!(matches!(clicks(&ide, "Revisión")[..], [Msg::Run(Cmd::Review(ReviewBase::Session))]));
    assert!(matches!(clicks(&ide, "Volver (Ctrl+`)")[..], [Msg::Run(Cmd::Terminal)]));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_click_on_a_tree_row_reaches_the_view() {
    let dir = scratch("click-row");
    let (mut ide, _) = ide(&dir);
    ide.rows = vec![row("src", 0, true, true), row("src/cart.ts", 1, false, false)];
    assert!(matches!(clicks(&ide, "cart.ts")[..], [Msg::RowClicked(ref p)] if p == "src/cart.ts"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn typing_in_the_search_box_runs_the_search() {
    let dir = scratch("type-search");
    let (mut ide, _) = ide(&dir);
    ide.side = Some(Side::Search);
    let p = palette();
    let mut ui = iced_test::simulator(view(&ide, &p));
    let _ = ui.click(iced::widget::Id::new(SEARCH_INPUT));
    let _ = ui.typewrite("total");
    let typed: Vec<String> = ui
        .into_messages()
        .filter_map(|m| match m {
            Msg::SearchInput(t) => Some(t),
            _ => None,
        })
        .collect();
    assert_eq!(typed.last().map(String::as_str), Some("total"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_palette_box_lists_commands_with_their_keys() {
    let dir = scratch("palette-view");
    let (mut ide, _) = ide(&dir);
    let _ = ide.run(Cmd::Palette);
    let _ = ide.update(Msg::QuickInput(">peek".into()));
    let msgs = clicks(&ide, "Ver la definición aquí (peek)");
    assert!(matches!(msgs[..], [Msg::QuickPick(0)]), "{msgs:?}");
    let p = palette();
    let mut ui = iced_test::simulator(view(&ide, &p));
    assert!(ui.find("Alt+F12").is_ok());
    let _ = std::fs::remove_dir_all(dir);
}

// ---- stale indexes ------------------------------------------------------------------------

#[test]
fn a_click_that_arrives_after_the_rows_changed_opens_the_row_clicked() {
    let dir = scratch("stale-row");
    let (mut ide, _) = ide(&dir);
    ide.rows = vec![row("src", 0, true, true), row("src/cart.ts", 1, false, false)];
    // A new file appeared above it between the frame and the click.
    ide.rows.insert(1, row("src/a.ts", 1, false, false));
    let _ = ide.update(Msg::RowClicked("src/cart.ts".into()));
    assert_eq!(ide.editor().and_then(Editor::path), Some(dir.join("src/cart.ts").as_path()));
    // A row that is gone opens nothing and does not panic.
    let _ = ide.update(Msg::RowClicked("src/gone.ts".into()));
    assert_eq!(ide.tabs.len(), 1);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn closing_a_tab_twice_never_closes_its_neighbour() {
    let dir = scratch("stale-tab");
    let (mut ide, _) = ide(&dir);
    let _ = ide.open(&dir.join("src/cart.ts"), None);
    let _ = ide.open(&dir.join("src/types.ts"), None);
    let cart = ide.tabs[0].key();
    let _ = ide.update(Msg::CloseTab(cart.clone()));
    let _ = ide.update(Msg::CloseTab(cart));
    assert_eq!(ide.tabs.len(), 1);
    assert_eq!(ide.tabs[0].title(), "types.ts");
    let _ = ide.update(Msg::SelectTab(TabKey::File(dir.join("nothing.ts"))));
    assert_eq!(ide.active, 0);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_review_answer_after_a_reload_lands_on_its_own_file() {
    let dir = scratch("stale-review");
    let (mut ide, _) = ide(&dir);
    let _ = ide.run(Cmd::Review(ReviewBase::Session));
    let _ = ide.update(Msg::Reviewed(ReviewBase::Session, review_answer(false)));
    let text = "export type Money = number;\n".repeat(3);
    let _ = ide.update(Msg::ReviewText(ReviewBase::Session, "src/types.ts".into(), Some(text)));
    let _ =
        ide.update(Msg::ReviewText(ReviewBase::Session, "src/gone.ts".into(), Some("x".into())));
    let Some(Tab::Review(review)) = ide.tabs.get(ide.active) else { panic!("no review tab") };
    let files = review.view.as_ref().expect("loaded").files();
    assert!(files[0].text.is_none(), "src/cart.ts did not get another file's text");
    assert_eq!(files[1].text.as_ref().map(Vec::len), Some(3));
    let _ = std::fs::remove_dir_all(dir);
}

// ---- explorer file operations -------------------------------------------------------------

#[test]
fn right_click_lists_the_gtk_entries_and_ver_cambios_only_for_a_changed_file() {
    let dir = scratch("menu");
    let (mut ide, _) = ide(&dir);
    let mut changed = row("src/cart.ts", 1, false, false);
    changed.change = Some("M".into());
    ide.rows = vec![row("src", 0, true, true), changed, row("src/types.ts", 1, false, false)];
    let _ = ide.update(Msg::RowMenu(Some("src/cart.ts".into())));
    let labels: Vec<&str> = ide.menu.as_ref().expect("menu").items().iter().map(|i| i.0).collect();
    assert_eq!(
        labels,
        [
            "Archivo nuevo",
            "Carpeta nueva",
            "Ver cambios",
            "Copiar ruta",
            "Copiar ruta relativa",
            "Copiar nombre",
            "Duplicar",
            "Abrir terminal acá",
            "Buscar en esta carpeta",
            "Abrir la carpeta contenedora",
            "Abrir con otra aplicación",
            "Renombrar",
            "Borrar",
        ]
    );
    let _ = ide.update(Msg::MenuPick(MenuItem::ViewChanges));
    assert!(matches!(
        ide.tabs.get(ide.active),
        Some(Tab::Review(r)) if r.base == ReviewBase::Uncommitted
            && r.reveal.as_deref() == Some("src/cart.ts")
    ));
    let _ = ide.update(Msg::RowMenu(Some("src/types.ts".into())));
    let items = ide.menu.as_ref().expect("menu").items();
    assert!(!items.iter().any(|i| i.0 == "Ver cambios"));
    // The empty space below the rows is the worktree: no rename or delete of it.
    let _ = ide.update(Msg::RowMenu(None));
    let menu = ide.menu.as_ref().expect("menu");
    assert!(menu.is_dir && menu.path.is_empty());
    assert!(!menu.items().iter().any(|i| i.0 == "Borrar" || i.0 == "Duplicar"));
    let _ = ide.update(Msg::Escape);
    assert!(ide.menu.is_none());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_new_file_from_the_menu_is_named_inline_made_and_opened() {
    let dir = scratch("new-file");
    let (mut ide, log) = ide(&dir);
    ide.rows = vec![row("src", 0, true, false)];
    let _ = ide.update(Msg::RowMenu(Some("src".into())));
    let _ = ide.update(Msg::MenuPick(MenuItem::NewFile));
    assert_eq!(ide.naming, Some(files::Pending::NewFile("src".into())));
    assert!(ide.expanded.contains("src"), "the folder opens to show the box");
    assert!(ide.menu.is_none());
    let _ = ide.update(Msg::NameInput("money.ts".into()));
    let _ = ide.update(Msg::NameSubmit);
    assert!(dir.join("src/money.ts").is_file());
    assert_eq!(ide.editor().and_then(Editor::path), Some(dir.join("src/money.ts").as_path()));
    assert!(ide.naming.is_none());
    assert!(sent(&log).iter().any(|r| matches!(r, CodeRequest::Rows { .. })));
    // The same name again is an error that waits for "Entendido".
    let _ = ide.update(Msg::NewFile);
    assert_eq!(ide.naming, Some(files::Pending::NewFile(String::new())));
    let _ = ide.update(Msg::NameInput("src/money.ts".into()));
    let _ = ide.update(Msg::NameSubmit);
    assert_eq!(ide.error.as_deref(), Some("Ese archivo ya existe"));
    let enter = press(Key::Named(Named::Enter), Modifiers::empty());
    let _ = ide.key(&enter);
    assert!(ide.error.is_none(), "Enter closes the error, as Esc does");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn rename_preselects_the_name_and_delete_asks_first() {
    let dir = scratch("rename-delete");
    let (mut ide, _) = ide(&dir);
    ide.rows = vec![row("src", 0, true, true), row("src/cart.ts", 1, false, false)];
    let _ = ide.update(Msg::RowMenu(Some("src/cart.ts".into())));
    let _ = ide.update(Msg::MenuPick(MenuItem::Rename));
    assert_eq!(ide.name, "cart.ts");
    let _ = ide.update(Msg::NameInput("basket.ts".into()));
    let _ = ide.update(Msg::NameSubmit);
    assert!(dir.join("src/basket.ts").is_file() && !dir.join("src/cart.ts").exists());
    ide.rows = vec![row("src", 0, true, true), row("src/basket.ts", 1, false, false)];
    let _ = ide.update(Msg::RowMenu(Some("src/basket.ts".into())));
    let _ = ide.update(Msg::MenuPick(MenuItem::Delete));
    assert_eq!(ide.confirm, Some(dir.join("src/basket.ts")));
    let _ = ide.key(&press(Key::Named(Named::Escape), Modifiers::empty()));
    assert!(ide.confirm.is_none() && dir.join("src/basket.ts").exists(), "Esc cancels");
    let _ = ide.update(Msg::RowMenu(Some("src/basket.ts".into())));
    let _ = ide.update(Msg::MenuPick(MenuItem::Delete));
    let _ = ide.update(Msg::ConfirmDelete(true));
    assert!(!dir.join("src/basket.ts").exists());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn duplicate_opens_the_copy_and_search_here_limits_the_search() {
    let dir = scratch("dup-search");
    let (mut ide, _) = ide(&dir);
    ide.rows = vec![row("src", 0, true, true), row("src/cart.ts", 1, false, false)];
    let _ = ide.update(Msg::RowMenu(Some("src/cart.ts".into())));
    let _ = ide.update(Msg::MenuPick(MenuItem::Duplicate));
    assert_eq!(ide.editor().and_then(Editor::path), Some(dir.join("src/cart copia.ts").as_path()));
    let _ = ide.update(Msg::RowMenu(Some("src/cart.ts".into())));
    let _ = ide.update(Msg::MenuPick(MenuItem::SearchHere));
    assert_eq!(ide.side, Some(Side::Search));
    assert_eq!(ide.search.inside.as_deref(), Some("src"));
    let _ = ide.update(Msg::SearchIn(None));
    assert_eq!(ide.search.inside, None, "Buscar en todo el worktree clears it");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn open_folders_come_back_in_a_new_view_of_the_same_worktree() {
    let dir = scratch("keep-folders");
    let state = dir.join("state/explorer.json");
    let (mut ide, _) = ide(&dir);
    ide.keep_folders_in(state.clone());
    ide.rows = vec![row("src", 0, true, false)];
    let _ = ide.update(Msg::RowClicked("src".into()));
    let (mut again, _) = self::ide(&dir);
    again.keep_folders_in(state.clone());
    assert!(again.expanded.contains("src"));
    let _ = again.update(Msg::CollapseAll);
    let (mut third, _) = self::ide(&dir);
    third.keep_folders_in(state);
    assert!(third.expanded.is_empty(), "Plegar todo is kept too");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_explorer_header_and_the_menu_reach_their_messages() {
    let dir = scratch("header-view");
    let (mut ide, _) = ide(&dir);
    use crate::icons::Icon;
    assert!(matches!(clicks(&ide, Icon::FilePlus.glyph())[..], [Msg::NewFile]));
    assert!(matches!(clicks(&ide, Icon::Refresh.glyph())[..], [Msg::ReloadTree]));
    ide.rows = vec![row("src/cart.ts", 0, false, false)];
    let _ = ide.update(Msg::RowMenu(Some("src/cart.ts".into())));
    let p = palette();
    let mut ui = iced_test::simulator(view::menu(&ide, &p).expect("menu"));
    let _ = ui.click("Borrar");
    let msgs: Vec<Msg> = ui.into_messages().collect();
    assert!(matches!(msgs[..], [Msg::MenuPick(MenuItem::Delete)]), "{msgs:?}");
    ide.confirm = Some(dir.join("src/cart.ts"));
    let mut ui = iced_test::simulator(view(&ide, &p));
    assert!(ui.find("¿Borrar «cart.ts»?").is_ok());
    let _ = ui.click("Borrar");
    let msgs: Vec<Msg> = ui.into_messages().collect();
    assert!(msgs.iter().any(|m| matches!(m, Msg::ConfirmDelete(true))), "{msgs:?}");
    ide.confirm = None;
    ide.error = Some("No se pudo borrar".into());
    assert!(matches!(clicks(&ide, "Entendido")[..], [Msg::ErrorClose]));
    let _ = std::fs::remove_dir_all(dir);
}

// ---- workspace symbols, search, navigation and chrome -------------------------------------

#[test]
fn a_hash_in_quick_open_asks_for_workspace_symbols_and_enter_opens_one() {
    let dir = scratch("hash");
    let cart = dir.join("src/cart.ts");
    let found = hangar_proto::code::FoundSymbol {
        name: "total".into(),
        kind: 13,
        container: None,
        place: hangar_proto::code::Place {
            path: cart.clone(),
            span: hangar_proto::code::Span {
                start: hangar_proto::code::Point { line: 1, column: 10 },
                ..Default::default()
            },
        },
    };
    let (ask, log) = fake(move |r| match r {
        CodeRequest::WorkspaceSymbols { .. } => {
            Ok(CodeAnswer::Found { symbols: vec![found.clone()], index: true })
        }
        _ => Ok(CodeAnswer::Rows { rows: vec![] }),
    });
    let mut ide = Ide::new("s1".into(), dir.clone(), ask, Theme::bundled("dark"));
    let _ = ide.key(&press(ch("t"), CTRL));
    assert_eq!(ide.quick.as_ref().map(|q| q.text.as_str()), Some("#"));
    let _ = ide.update(Msg::QuickInput("#tot".into()));
    let seq = ide.quick.as_ref().map(|q| q.seq).unwrap_or(0);
    let asked = sent(&log).into_iter().rev().find_map(|r| match r {
        CodeRequest::WorkspaceSymbols { query, .. } => Some(query),
        _ => None,
    });
    assert_eq!(asked.as_deref(), Some("tot"));
    let reply = (ide.ask)(CodeRequest::WorkspaceSymbols {
        worktree: dir.clone(),
        query: "tot".into(),
        limit: 50,
    })
    .recv()
    .expect("answer");
    let _ = ide.update(Msg::QuickSymbols(seq, reply));
    assert_eq!(ide.quick_len(), 1);
    let p = palette();
    let mut ui = iced_test::simulator(view(&ide, &p));
    assert!(ui.find("src/cart.ts:2").is_ok());
    assert!(ui.find("Del índice de nombres de Hangar").is_ok());
    drop(ui);
    let _ = ide.key(&press(Key::Named(Named::Enter), Modifiers::empty()));
    let editor = ide.editor().expect("opened");
    assert_eq!(editor.path(), Some(cart.as_path()));
    assert!(editor.status().starts_with("línea 2, columna 11"), "{}", editor.status());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn search_results_say_how_many_and_cut_the_line_around_the_match() {
    assert_eq!(view::summary(0, 0, false), "Sin resultados");
    assert_eq!(view::summary(1, 1, false), "1 resultado");
    assert_eq!(view::summary(5, 1, false), "5 resultados en 1 archivo");
    assert_eq!(view::summary(9, 3, true), "más de 9 resultados en 3 archivos");
    let (before, found, after) = view::split_hit("    let año = total;", 16, 5, false);
    assert_eq!((before.as_str(), found.as_str(), after.as_str()), ("let año = ", "total", ";"));
    let (before, found, _) = view::split_hit("x", 99, 1, false);
    assert_eq!((before.as_str(), found.as_str()), ("x", ""), "a column past the line");
    assert_eq!(NOT_FINISHED, "La búsqueda no terminó.");
}

#[test]
fn alt_left_walks_the_editors_places_then_leaves_the_code_view() {
    let dir = scratch("back");
    let (mut ide, _) = ide(&dir);
    let _ = ide.open(&dir.join("src/cart.ts"), None);
    let at = Location { path: dir.join("src/cart.ts"), line: 0, col: 0 };
    let _ = ide.outcomes(vec![Outcome::Navigate {
        from: at.clone(),
        to: Location { path: dir.join("src/types.ts"), line: 0, col: 0 },
    }]);
    assert_eq!(ide.tabs.len(), 2);
    let _ = ide.outcomes(vec![Outcome::Back(at.clone())]);
    assert!(ide.on, "the first Alt+Left goes back to cart.ts");
    assert_eq!(ide.editor().and_then(Editor::path), Some(dir.join("src/cart.ts").as_path()));
    let _ = ide.outcomes(vec![Outcome::Back(at)]);
    assert!(!ide.on, "with no places left, back to the window's previous view");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn ctrl_b_hides_the_side_panel_and_brings_the_same_one_back_at_its_width() {
    let dir = scratch("ctrl-b");
    let (mut ide, _) = ide(&dir);
    let _ = ide.run(Cmd::Search);
    let _ = ide.key(&press(ch("b"), CTRL));
    assert_eq!(ide.side, None);
    let _ = ide.update(Msg::SideDrag(true));
    let _ = ide.update(Msg::SideMove(5000.0));
    let _ = ide.update(Msg::SideDrag(false));
    let _ = ide.update(Msg::SideMove(10.0));
    let width = ide.side_width;
    assert!((160.0..5000.0).contains(&width), "clamped: {width}");
    let _ = ide.key(&press(ch("b"), CTRL));
    assert_eq!(ide.side, Some(Side::Search));
    assert_eq!(ide.side_width, width, "a move after letting go changes nothing");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_narrow_window_opens_files_without_the_minimap() {
    let dir = scratch("minimap");
    let (mut ide, _) = ide(&dir);
    let _ = ide.open(&dir.join("src/cart.ts"), None);
    ide.wide = false;
    let _ = ide.open(&dir.join("src/types.ts"), None);
    assert!(!ide.editor().is_some_and(|e| e.minimap));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn tabs_breadcrumb_and_panel_buttons_share_one_row() {
    let dir = scratch("one-row");
    let (mut ide, _) = ide(&dir);
    let _ = ide.open(&dir.join("src/cart.ts"), None);
    assert_eq!(view::breadcrumb(&ide).as_deref(), Some("src › cart.ts"));
    let p = palette();
    let mut ui = iced_test::simulator(view(&ide, &p));
    for label in ["cart.ts", "src › cart.ts", "Archivos", "Revisión"] {
        assert!(ui.find(label).is_ok(), "{label} is drawn");
    }
    assert!(ui.find("Ctrl+P Ir al archivo").is_err(), "the palette holds it");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_review_offers_only_the_diff_or_the_whole_file() {
    let dir = scratch("full-toggle");
    let (mut ide, log) = ide(&dir);
    let _ = ide.run(Cmd::Review(ReviewBase::Session));
    let _ = ide.update(Msg::Reviewed(ReviewBase::Session, review_answer(false)));
    let msgs = clicks(&ide, "Archivo completo");
    let full = |m: &Msg| matches!(m, Msg::DiffIn(_, DiffMessage::SetFull(true)));
    assert!(msgs.iter().any(full), "{msgs:?}");
    let _ = ide.update(Msg::Diff(DiffMessage::SetFull(true)));
    // The whole file stays on when the agent changes something and the review is read again.
    let _ = ide.update(Msg::Reviewed(ReviewBase::Session, review_answer(false)));
    let Some(Tab::Review(review)) = ide.tabs.get(ide.active) else { panic!("no review tab") };
    assert!(review.view.as_ref().is_some_and(|v| v.full));
    assert!(sent(&log).iter().any(|r| matches!(r, CodeRequest::Review { .. })));
    let _ = std::fs::remove_dir_all(dir);
}

// ---- replace across files ---------------------------------------------------------------

fn pattern(query: &str, with: &str, regex: bool) -> replace::Pattern {
    replace::Pattern {
        query: query.into(),
        with: with.into(),
        options: FindOptions { regex, ..FindOptions::default() },
    }
}

#[test]
fn the_preview_strikes_each_match_and_shows_its_replacement() {
    use replace::Piece::{Added, Removed, Same};
    let pieces = replace::preview("    const x = total + total;", &pattern("total", "sum", false));
    assert_eq!(
        pieces,
        Some(vec![
            Same("const x = ".into()),
            Removed("total".into()),
            Added("sum".into()),
            Same(" + ".into()),
            Removed("total".into()),
            Added("sum".into()),
            Same(";".into()),
        ])
    );
    let groups = replace::preview("let a = 1;", &pattern(r"(\w+) = 1", "$1 = 2", true));
    assert_eq!(
        groups,
        Some(vec![
            Same("let ".into()),
            Removed("a = 1".into()),
            Added("a = 2".into()),
            Same(";".into())
        ])
    );
    assert_eq!(replace::preview("nothing here", &pattern("total", "sum", false)), None);
    assert_eq!(replace::preview("bad (", &pattern("(", "x", true)), None, "a broken pattern");
}

#[test]
fn replacing_on_disk_respects_case_word_and_keeps_line_endings() {
    let dir = scratch("replace-disk");
    let file = dir.join("src/crlf.ts");
    std::fs::write(&file, "Total total\r\ntotals total\r\n").expect("file");
    let mut p = pattern("total", "sum", false);
    p.options.case_sensitive = true;
    p.options.whole_word = true;
    let done = replace::write(vec![replace::Target { path: file.clone(), line: None }], &p);
    assert_eq!((done.files, done.changes), (1, 2));
    assert_eq!(std::fs::read_to_string(&file).expect("read"), "Total sum\r\ntotals sum\r\n");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn one_hit_replaces_only_its_line_and_a_stale_line_is_left_alone() {
    let dir = scratch("replace-hit");
    let file = dir.join("src/cart.ts");
    let p = pattern("total", "sum", false);
    let hit = |line: u32, seen: &str| replace::Target {
        path: file.clone(),
        line: Some((line, seen.into())),
    };
    let done = replace::write(vec![hit(2, "const x = total;")], &p);
    assert_eq!(done.changes, 1);
    assert_eq!(
        std::fs::read_to_string(&file).expect("read"),
        "export const total = 1;\nconst x = sum;\n"
    );
    // The search saw another text on line 1: nothing is written there.
    let done = replace::write(vec![hit(1, "export const total = 99;")], &p);
    assert_eq!((done.changes, done.stale.len()), (0, 1));
    let done = replace::write(vec![hit(40, "gone")], &p);
    assert_eq!(done.stale.len(), 1, "a line past the end is stale, not a panic");
    let words = replace::notice(&done, &replace::Done::default());
    assert!(words.contains("cart.ts: cambió desde la búsqueda"), "{words}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_replace_on_an_open_tab_edits_its_buffer_and_leaves_the_disk() {
    let dir = scratch("replace-open");
    let file = dir.join("src/cart.ts");
    let (mut ide, _) = ide(&dir);
    let _ = ide.open(&file, None);
    ide.search.query = "total".into();
    ide.search.replace = Some("sum".into());
    ide.search.hits =
        vec![Hit { path: file.clone(), line: 2, column: 11, text: "const x = total;".into() }];
    let _ = ide.update(Msg::ReplaceHit(file.clone(), 2));
    let editor = ide.editor().expect("open tab");
    assert_eq!(editor.buffer().text(), "export const total = 1;\nconst x = sum;\n");
    assert!(editor.is_dirty(), "the change waits for Ctrl+S like any other edit");
    assert_eq!(
        std::fs::read_to_string(&file).expect("read"),
        "export const total = 1;\nconst x = total;\n",
        "the file on disk is untouched"
    );
    // A hit that is no longer in the list does nothing.
    let _ = ide.update(Msg::ReplaceHit(file.clone(), 9));
    assert_eq!(ide.editor().map(|e| e.buffer().text().matches("sum").count()), Some(1));
    let _ = ide.update(Msg::Replaced(
        replace::Done::default(),
        replace::Done { files: 1, changes: 1, ..Default::default() },
    ));
    assert_eq!(ide.notice.as_deref(), Some("1 reemplazo; 1 archivo abierto quedó sin guardar"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_search_panel_offers_replace_with_its_preview_and_buttons() {
    let dir = scratch("replace-view");
    let (mut ide, _) = ide(&dir);
    ide.side = Some(Side::Search);
    ide.search.query = "total".into();
    let file = dir.join("src/cart.ts");
    ide.search.hits =
        vec![Hit { path: file.clone(), line: 2, column: 11, text: "const x = total;".into() }];
    ide.search.shown = view::SHOW_MORE;
    assert!(matches!(clicks(&ide, "Reemplazar…")[..], [Msg::SearchReplaceToggle]));
    let _ = ide.update(Msg::SearchReplaceToggle);
    assert!(matches!(clicks(&ide, "Reemplazar todo")[..], [Msg::ReplaceAll]));
    let msgs = clicks(&ide, "Reemplazar");
    assert!(matches!(&msgs[..], [Msg::ReplaceHit(p, 2)] if *p == file), "{msgs:?}");

    let p = palette();
    let mut ui = iced_test::simulator(view(&ide, &p));
    let _ = ui.click(iced::widget::Id::new(REPLACE_INPUT));
    let _ = ui.typewrite("sum");
    let typed: Vec<String> = ui
        .into_messages()
        .filter_map(|m| match m {
            Msg::SearchReplaceInput(t) => Some(t),
            _ => None,
        })
        .collect();
    assert_eq!(typed.last().map(String::as_str), Some("sum"));
    let _ = ide.update(Msg::SearchReplaceToggle);
    assert_eq!(ide.search.replace, None, "× closes the box");
    let _ = std::fs::remove_dir_all(dir);
}

// ---- staging hunks ----------------------------------------------------------------------

#[test]
fn uncommitted_hunks_stage_staged_hunks_unstage_and_the_rest_offer_nothing() {
    assert_eq!(hunk_action(&ReviewBase::Uncommitted), Some(HunkAction::Stage));
    assert_eq!(hunk_action(&ReviewBase::Staged), Some(HunkAction::Unstage));
    assert_eq!(hunk_action(&ReviewBase::Session), None);
    assert_eq!(hunk_action(&ReviewBase::Commit { sha: "abc".into() }), None);
    let dir = scratch("hunk-action");
    let (mut ide, log) = ide(&dir);
    let _ = ide.run(Cmd::Review(ReviewBase::Staged));
    assert_eq!(ide.tabs[ide.active].title(), "Revisión · Preparados");
    let _ = ide.update(Msg::Reviewed(ReviewBase::Staged, review_answer(false)));
    let Some(Tab::Review(review)) = ide.tabs.get(ide.active) else { panic!("no review tab") };
    assert_eq!(review.view.as_ref().and_then(|v| v.hunk_action()), Some(HunkAction::Unstage));
    let msgs = clicks(&ide, "Sin commitear");
    assert!(
        msgs.iter().any(|m| matches!(m, Msg::Run(Cmd::Review(ReviewBase::Uncommitted)))),
        "{msgs:?}"
    );
    {
        let p = palette();
        let mut ui = iced_test::simulator(view(&ide, &p));
        assert!(ui.find("Preparados").is_ok(), "the switcher offers the staged review");
    }

    let before = sent(&log).len();
    let _ = ide.update(Msg::HunkApplied(HunkAction::Unstage, Err("patch does not apply".into())));
    assert_eq!(
        ide.notice.as_deref(),
        Some("No se pudo quitar el bloque de preparados: patch does not apply")
    );
    let after = sent(&log);
    assert!(
        after
            .get(before..)
            .unwrap_or_default()
            .iter()
            .any(|r| matches!(r, CodeRequest::Review { base: ReviewBase::Staged, .. })),
        "the open review is read again"
    );
    let _ = ide.update(Msg::HunkApplied(HunkAction::Stage, Ok(())));
    assert_eq!(ide.notice.as_deref(), Some("Bloque preparado"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_commits_panel_filters_by_message_or_author_and_counts_the_commits() {
    let dir = scratch("commits");
    let (mut ide, _) = ide(&dir);
    ide.page = Page::Commits;
    let commit = |sha: &str, subject: &str, author: &str| Commit {
        sha: sha.into(),
        short: sha[..7].into(),
        subject: subject.into(),
        author: author.into(),
        when: "hace 2 horas".into(),
    };
    let _ = ide.update(Msg::CommitsRead(vec![
        commit("1111111aaaa", "fix: el filtro de fechas", "Ana"),
        commit("2222222bbbb", "docs: el README", "Beto"),
    ]));
    let p = palette();
    {
        let mut ui = iced_test::simulator(view::page_view(&ide, Page::Commits, &p));
        assert!(ui.find("los últimos 2 commits").is_ok());
        assert!(ui.find("Filtrar por mensaje o autor").is_ok(), "the filter's placeholder");
        assert!(ui.find("fix: el filtro de fechas").is_ok());
    }
    let _ = ide.update(Msg::CommitFilter("beto".into()));
    let mut ui = iced_test::simulator(view::page_view(&ide, Page::Commits, &p));
    assert!(ui.find("docs: el README").is_ok(), "the author matches");
    assert!(ui.find("fix: el filtro de fechas").is_err(), "the other is filtered out");
    let _ = ui.click(crate::icons::Icon::Refresh.glyph());
    let reload: Vec<Msg> = ui.into_messages().collect();
    assert!(matches!(reload[..], [Msg::CommitsReload]), "Volver a leer el historial");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_empty_review_says_nothing_changed_and_volver_a_leer_reads_it_again() {
    let dir = scratch("empty-review");
    let (mut ide, _) = ide(&dir);
    let _ = ide.run(Cmd::Review(ReviewBase::Uncommitted));
    let empty = Ok(CodeAnswer::Review {
        base: None,
        from: ReviewFrom::Requested,
        viewed: 0,
        files: vec![],
    });
    let _ = ide.update(Msg::Reviewed(ReviewBase::Uncommitted, empty));
    let p = palette();
    let mut ui = iced_test::simulator(view(&ide, &p));
    assert!(ui.find("Nada cambió todavía").is_ok());
    drop(ui);
    let msgs = clicks(&ide, "Volver a leer");
    assert!(matches!(&msgs[..], [Msg::Run(Cmd::Review(ReviewBase::Uncommitted))]), "{msgs:?}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_search_panel_shows_more_results_on_request_and_offers_its_toggles() {
    let dir = scratch("more");
    let (mut ide, _) = ide(&dir);
    ide.side = Some(Side::Search);
    ide.search.query = "total".into();
    let file = dir.join("src/cart.ts");
    ide.search.hits = (1..=8)
        .map(|line| Hit { path: file.clone(), line, column: 1, text: "total".into() })
        .collect();
    ide.search.shown = 3;
    let p = palette();
    {
        let mut ui = iced_test::simulator(view(&ide, &p));
        assert!(ui.find("Mostrar 5 resultados más").is_ok());
        for toggle in ["Aa", "ab", ".*"] {
            assert!(ui.find(toggle).is_ok(), "the {toggle} toggle");
        }
        assert!(ui.find("Incluir, por ejemplo *.rs").is_ok(), "the include box");
    }
    assert!(matches!(clicks(&ide, "Mostrar 5 resultados más")[..], [Msg::SearchMore]));
    let _ = ide.update(Msg::SearchMore);
    assert_eq!(ide.search.shown, 3 + view::SHOW_MORE, "more are drawn");
    assert!(matches!(clicks(&ide, "Aa")[..], [Msg::SearchToggle(SearchOption::Case)]));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_file_tab_with_unsaved_edits_wears_a_dot_instead_of_its_cross() {
    let dir = scratch("dirty");
    let (mut ide, _) = ide(&dir);
    let _ = ide.open(&dir.join("src/cart.ts"), None);
    let p = palette();
    {
        let mut ui = iced_test::simulator(view(&ide, &p));
        assert!(ui.find("●").is_err(), "a clean tab has its cross");
    }
    let typed = EditorMessage::Key {
        key: ch("x"),
        physical: Physical::Code(Code::KeyX),
        modifiers: Modifiers::empty(),
        text: Some("x".into()),
    };
    let _ = ide.update(Msg::Editor(typed));
    assert!(ide.editor().is_some_and(|e| e.is_dirty()), "typing made it dirty");
    let mut ui = iced_test::simulator(view(&ide, &p));
    assert!(ui.find("●").is_ok(), "the unsaved tab wears a dot");
    drop(ui);
    let _ = std::fs::remove_dir_all(dir);
}

// ---- trust -----------------------------------------------------------------------------

fn refused(message: &str) -> CodeReply {
    Ok(CodeAnswer::Unavailable { server: None, install: None, message: message.into() })
}

fn trust_requests(log: &Log) -> usize {
    sent(log).iter().filter(|r| matches!(r, CodeRequest::Trust { .. })).count()
}

#[test]
fn opening_a_file_asks_about_the_repository_and_trusting_it_starts_its_server() {
    let dir = scratch("trust");
    let (mut ide, log) = ide(&dir);
    let _ = ide.start();
    let _ = ide.update(Msg::Open(dir.join("src/cart.ts"), None));
    let probe = sent(&log).into_iter().find(|r| matches!(r, CodeRequest::Symbols { .. }));
    assert!(
        matches!(&probe, Some(CodeRequest::Symbols { cursor }) if cursor.path.ends_with("cart.ts")),
        "the first file asks for its server: {probe:?}"
    );
    let _ = ide.update(Msg::Open(dir.join("src/types.ts"), None));
    let probes = sent(&log).iter().filter(|r| matches!(r, CodeRequest::Symbols { .. })).count();
    assert_eq!(probes, 1, "once per view");

    let _ = ide.update(Msg::TrustProbe(refused(hangar_proto::code::UNTRUSTED)));
    assert!(ide.trust_question && ide.modal());
    let _ = ide.update(Msg::TrustAnswer(true));
    assert!(!ide.trust_question);
    let trust = CodeRequest::Trust { worktree: dir.clone(), trust: true };
    assert_eq!(sent(&log).last(), Some(&trust));
    let _ = ide.update(Msg::Trusted(Ok(CodeAnswer::Trust { trusted: true, asked: true })));
    let retried = sent(&log).into_iter().last();
    assert!(
        matches!(&retried, Some(CodeRequest::Symbols { cursor }) if cursor.path.ends_with("types.ts")),
        "the open file's server starts at once: {retried:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_daemon_from_before_trust_is_never_sent_a_trust_request() {
    let dir = scratch("trust-old");
    let (mut ide, log) = ide(&dir);
    let _ = ide.start();
    let _ = ide.update(Msg::Open(dir.join("src/cart.ts"), None));
    // An older daemon starts the server and answers as it always did.
    let _ = ide.update(Msg::TrustProbe(Ok(CodeAnswer::Symbols { symbols: vec![] })));
    let _ = ide.update(Msg::TrustProbe(refused("typescript-language-server: sin servidor")));
    assert!(!ide.trust_question && !ide.offer_trust);
    assert_eq!(trust_requests(&log), 0, "an unknown request would drop the connection");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn esc_puts_the_question_off_until_the_next_window() {
    let dir = scratch("trust-esc");
    let (mut ide, log) = ide(&dir);
    let _ = ide.update(Msg::TrustProbe(refused(hangar_proto::code::UNTRUSTED)));
    let _ = ide.key(&press(Key::Named(Named::Enter), Modifiers::empty()));
    assert!(ide.trust_question, "Enter does not trust a repository");
    let _ = ide.key(&press(Key::Named(Named::Escape), Modifiers::empty()));
    assert!(!ide.trust_question);
    assert_eq!(trust_requests(&log), 0, "Esc records no answer");

    // The next refusal in this window offers trust in the notice instead of asking again.
    let _ = ide.update(Msg::TrustProbe(refused(hangar_proto::code::UNTRUSTED)));
    assert!(!ide.trust_question);
    assert_eq!(ide.notice.as_deref(), Some(hangar_proto::code::UNTRUSTED));
    let p = palette();
    let mut ui = iced_test::simulator(view(&ide, &p));
    let _ = ui.click(view::TRUST_ACTION);
    let msgs: Vec<Msg> = ui.into_messages().collect();
    assert!(matches!(msgs[..], [Msg::TrustAnswer(true)]), "{msgs:?}");

    // A new window asks again.
    let (mut next, _) = self::ide(&dir);
    let _ = next.update(Msg::TrustProbe(refused(hangar_proto::code::UNTRUSTED)));
    assert!(next.trust_question);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn not_now_is_kept_and_the_notice_still_offers_trust() {
    let dir = scratch("trust-no");
    let (mut ide, log) = ide(&dir);
    let _ = ide.update(Msg::TrustProbe(refused(hangar_proto::code::UNTRUSTED)));
    let p = palette();
    let mut ui = iced_test::simulator(view(&ide, &p));
    let _ = ui.click("Ahora no");
    let msgs: Vec<Msg> = ui.into_messages().collect();
    assert!(matches!(msgs[..], [Msg::TrustAnswer(false)]), "{msgs:?}");
    let _ = ide.update(Msg::TrustAnswer(false));
    let declined = CodeRequest::Trust { worktree: dir.clone(), trust: false };
    assert_eq!(sent(&log).last(), Some(&declined));

    let _ = ide.update(Msg::TrustProbe(refused(hangar_proto::code::DECLINED)));
    assert!(!ide.trust_question, "a kept answer is not asked again");
    assert_eq!(ide.notice.as_deref(), Some(hangar_proto::code::DECLINED));
    assert!(ide.offer_trust);
    let _ = ide.update(Msg::TrustAnswer(true));
    let trust = CodeRequest::Trust { worktree: dir.clone(), trust: true };
    assert_eq!(sent(&log).last(), Some(&trust));
    assert!(ide.notice.is_none() && !ide.offer_trust);
    let _ = std::fs::remove_dir_all(&dir);
}
