//! Timings on a large worktree, for `docs/files-experience.md`. Ignored by default; run with
//! `HANGAR_FILES_MEASURE=<scratch repo> cargo test -p hangar-files --test measure -- --ignored
//! --nocapture`. Never point it at a real worktree: it only reads, but it reads everything.

use hangar_files::{Base, FileIndex, Tree, diff, review};
use std::path::PathBuf;
use std::time::Instant;

fn timed<T>(label: &str, run: impl FnOnce() -> T) -> T {
    let started = Instant::now();
    let value = run();
    println!("{label}: {} ms", started.elapsed().as_millis());
    value
}

#[test]
#[ignore = "needs HANGAR_FILES_MEASURE pointing at a scratch repository"]
fn measure() {
    let Some(root) = std::env::var_os("HANGAR_FILES_MEASURE").map(PathBuf::from) else {
        eprintln!("skipped: HANGAR_FILES_MEASURE is not set");
        return;
    };
    let walked = timed("hangar_core::files::walk (today's quick open catalog)", || {
        hangar_core::files::walk(&root, 20_000)
    });
    println!("  files found: {} (capped at 20000)", walked.len());
    let all =
        timed("hangar_core::files::walk uncapped", || hangar_core::files::walk(&root, usize::MAX));
    println!("  files found: {}", all.len());
    let index = timed("FileIndex::scan (git ls-files)", || FileIndex::scan(&root).unwrap());
    println!("  files indexed: {}", index.len());
    timed("FileIndex::query first (prepares candidates)", || {
        index.query("mod3pkg12file7", 50, &[])
    });
    timed("FileIndex::query again", || index.query("pkg4file9", 50, &[]));
    timed("git status (today's marks)", || hangar_core::files::changes(&root));

    let mut tree = Tree::new(&root);
    timed("tree: read every folder and open it", || {
        let mut open: Vec<PathBuf> = Vec::new();
        loop {
            let missing = tree.missing();
            if missing.is_empty() {
                break;
            }
            for dir in missing {
                let entries = hangar_core::files::read_dir(&dir);
                open.extend(entries.iter().filter(|e| e.is_dir).map(|e| e.path.clone()));
                tree.insert_dir(dir, entries);
            }
            tree.set_expanded(open.clone());
        }
    });
    let rows = timed("tree.rows with every folder open", || tree.rows(Some(&index)));
    println!("  rows: {}", rows.len());
    let mut index = index;
    let touched = [root.join("src/mod0/pkg0/new.ts")];
    timed("FileIndex::refresh for one written file", || index.refresh(&touched).unwrap());

    let reviewed =
        timed("review::load working tree", || review::load(&root, &Base::WorkingTree).unwrap());
    let lines: usize = reviewed.files.iter().map(|f| f.added + f.removed).sum();
    println!("  files: {}, changed lines: {lines}", reviewed.files.len());
    let mut command = std::process::Command::new("git");
    command.arg("-C").arg(&root).args(["diff", "--no-ext-diff", "HEAD"]);
    let text = String::from_utf8_lossy(&command.output().unwrap().stdout).into_owned();
    timed("diff::parse with word marks", || diff::parse(&text));
    let big = root.join("big.ts");
    if big.exists() {
        let text = timed("read the 5000-line file", || hangar_core::files::readable(&big).unwrap());
        println!("  bytes: {}", text.len());
    }
}
