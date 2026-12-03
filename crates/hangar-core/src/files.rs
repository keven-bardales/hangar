use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Folders never worth walking into. Reading `node_modules` once would stall the tree for
/// seconds and show nothing anyone opened Hangar to look at.
const SKIP: &[&str] =
    &[".git", "node_modules", "target", "dist", "build", ".next", ".turbo", ".venv", "__pycache__"];

/// What git says about a file, which is the whole point of a tree inside an agent runner:
/// seeing what the agent touched without leaving the window.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Change {
    Modified,
    Added,
    Deleted,
    Untracked,
}

impl Change {
    pub fn css_class(self) -> &'static str {
        match self {
            Change::Modified => "ch-modified",
            Change::Added => "ch-added",
            Change::Deleted => "ch-deleted",
            Change::Untracked => "ch-untracked",
        }
    }

    /// The mark beside the name, the same letters git uses.
    pub fn mark(self) -> &'static str {
        match self {
            Change::Modified => "M",
            Change::Added => "A",
            Change::Deleted => "D",
            Change::Untracked => "?",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
}

/// One directory, folders first and then files, each group by name.
///
/// Hidden entries are kept, because `.github` and `.env.example` are things people look for,
/// but the heavy build folders of `SKIP` are not walked at all.
pub fn read_dir(dir: &Path) -> Vec<Entry> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut found: Vec<Entry> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let name = path.file_name()?.to_string_lossy().into_owned();
            if SKIP.contains(&name.as_str()) {
                return None;
            }
            let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
            Some(Entry { path, name, is_dir })
        })
        .collect();
    found.sort_by(|a, b| {
        b.is_dir.cmp(&a.is_dir).then(a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    found
}

/// Parses `git status --porcelain` into one change per absolute path.
fn parse_status(root: &Path, text: &str) -> HashMap<PathBuf, Change> {
    let mut found = HashMap::new();
    for line in text.lines() {
        if line.len() < 4 {
            continue;
        }
        let (code, rest) = line.split_at(2);
        let rest = rest.trim_start();
        // A rename reads as "old -> new"; the new name is the one on disk.
        let name = rest.rsplit(" -> ").next().unwrap_or(rest).trim_matches('"');
        let change = match code.trim() {
            "??" => Change::Untracked,
            c if c.contains('D') => Change::Deleted,
            c if c.contains('A') || c.contains('R') || c.contains('C') => Change::Added,
            _ => Change::Modified,
        };
        found.insert(root.join(name), change);
    }
    found
}

/// What changed in a worktree, keyed by absolute path. Runs `git`, so not on the main thread.
pub fn changes(worktree: &Path) -> HashMap<PathBuf, Change> {
    let out = crate::platform::command("git")
        .arg("-C")
        .arg(worktree)
        .args(["status", "--porcelain", "--untracked-files=normal"])
        .output();
    match out {
        Ok(out) if out.status.success() => {
            parse_status(worktree, &String::from_utf8_lossy(&out.stdout))
        }
        _ => HashMap::new(),
    }
}

/// The change to show on every row: a folder carries the mark when anything inside it changed,
/// so a closed tree still says where to look.
///
/// Keyed by path, because a tree with 300 rows against 200 changed files cost 60000
/// path-prefix comparisons per rebuild when each row scanned the change map. A folder takes
/// the change of the lowest changed path under it, so its letter is the same on every rebuild.
pub fn change_marks(root: &Path, changes: &HashMap<PathBuf, Change>) -> HashMap<PathBuf, Change> {
    let mut sorted: Vec<&PathBuf> = changes.keys().collect();
    sorted.sort();

    let mut marks: HashMap<PathBuf, Change> = HashMap::with_capacity(changes.len() * 2);
    for path in sorted {
        let Some(change) = changes.get(path).copied() else { continue };
        marks.insert(path.clone(), change);
        let mut cursor = path.parent();
        while let Some(dir) = cursor {
            if dir == root || !dir.starts_with(root) {
                break;
            }
            // Already marked means a lower path got here first and keeps the folder's letter.
            if marks.contains_key(dir) {
                break;
            }
            marks.insert(dir.to_path_buf(), change);
            cursor = dir.parent();
        }
    }
    marks
}

/// Every file under `root`, for the quick open list.
///
/// Bounded on purpose: a monorepo has hundreds of thousands of files and nobody scrolls a list
/// that long. The cap is what keeps opening the picker instant.
pub fn walk(root: &Path, limit: usize) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut queue = vec![root.to_path_buf()];
    while let Some(dir) = queue.pop() {
        if found.len() >= limit {
            break;
        }
        for entry in read_dir(&dir) {
            if entry.is_dir {
                queue.push(entry.path);
            } else if found.len() < limit {
                found.push(entry.path);
            }
        }
    }
    found
}

/// How well an already-lowercased needle matches a haystack, or `None` when it does not match.
///
/// Subsequence matching, the way an editor's file picker works: `aprs` finds `app/parser.rs`.
/// A higher score is a better match. Matching the start of a word, matching consecutive
/// characters and matching inside the file name rather than the directory all score higher,
/// because those are the matches a person means.
///
/// Takes the haystack already split into characters because the picker runs this over 20000
/// candidates per keystroke, and splitting the same path up each time is most of that work.
fn score_chars(
    needle_lower: &str,
    chars: &[char],
    lower: &[char],
    name_start: usize,
    byte_len: usize,
) -> Option<i32> {
    // Nothing typed matches everything equally, so the length penalty does not apply yet.
    if needle_lower.is_empty() {
        return Some(0);
    }
    let mut score = 0;
    let mut at = 0;
    let mut previous_hit: Option<usize> = None;
    for wanted in needle_lower.chars() {
        if wanted == ' ' {
            continue;
        }
        let hit = (at..lower.len()).find(|&i| lower[i] == wanted)?;
        score += 1;
        if previous_hit == Some(hit.wrapping_sub(1)) {
            score += 5;
        }
        let after_separator =
            hit == 0 || matches!(chars.get(hit - 1), Some('/') | Some('_') | Some('-') | Some('.'));
        if after_separator {
            score += 8;
        }
        if hit >= name_start {
            score += 3;
        }
        previous_hit = Some(hit);
        at = hit + 1;
    }
    // A short path that matched is a better answer than a long one that also did.
    Some(score - (byte_len as i32 / 12))
}

/// The same ranking as the file picker, for a picker whose entries are not paths.
///
/// One fuzzy matcher for the whole app: typing `crt` finds "corriendo los tests" in `Ctrl+K`
/// the way it finds `src/commits.rs` in the file picker. `needle_lower` is lowercased by the
/// caller, once per keystroke rather than once per entry.
pub fn score_text(text: &str, needle_lower: &str) -> Option<i32> {
    let chars: Vec<char> = text.chars().collect();
    let lower: Vec<char> = text.to_lowercase().chars().collect();
    // Nothing here is a path, so there is no file name to favour: the whole string counts.
    score_chars(needle_lower, &chars, &lower, 0, text.len())
}

/// One quick open candidate, with everything the ranker reads worked out once per walk.
pub struct Candidate {
    pub path: PathBuf,
    /// The path as the picker shows it, relative to the worktree.
    pub shown: String,
    chars: Vec<char>,
    lower: Vec<char>,
    name_start: usize,
}

impl Candidate {
    pub fn new(path: PathBuf, root: &Path) -> Candidate {
        let shown = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().into_owned();
        let chars: Vec<char> = shown.chars().collect();
        let lower: Vec<char> = shown.to_lowercase().chars().collect();
        let name_start = shown.rfind('/').map(|i| i + 1).unwrap_or(0);
        Candidate { path, shown, chars, lower, name_start }
    }

    fn score(&self, needle_lower: &str) -> Option<i32> {
        score_chars(needle_lower, &self.chars, &self.lower, self.name_start, self.shown.len())
    }
}

/// The best matches among candidates whose display strings are already built.
///
/// Keeps a heap of `limit` entries rather than sorting all 20000, so a keystroke costs the
/// scoring pass and nothing else. Equal scores keep catalog order, the way the sort did.
pub fn rank_prepared<'a>(
    candidates: &'a [Candidate],
    query: &str,
    limit: usize,
) -> Vec<&'a Candidate> {
    use std::cmp::Reverse;
    use std::collections::BinaryHeap;

    if limit == 0 {
        return Vec::new();
    }
    let needle = query.to_lowercase();
    // Ordered by score, then by the earlier catalog position; the heap's root is the worst kept.
    let mut best: BinaryHeap<Reverse<(i32, Reverse<usize>)>> = BinaryHeap::with_capacity(limit + 1);
    for (at, candidate) in candidates.iter().enumerate() {
        let Some(score) = candidate.score(&needle) else { continue };
        best.push(Reverse((score, Reverse(at))));
        if best.len() > limit {
            best.pop();
        }
    }
    let mut kept: Vec<(i32, Reverse<usize>)> = best.into_iter().map(|Reverse(key)| key).collect();
    kept.sort_by(|a, b| b.cmp(a));
    kept.into_iter().map(|(_, Reverse(at))| &candidates[at]).collect()
}

/// How many context lines a patch carries. `WHOLE_FILE` is large enough that git emits the
/// entire file around the hunks, which is the "full file with the diff" view.
pub const HUNKS_ONLY: u32 = 3;
pub const WHOLE_FILE: u32 = 100_000;

/// The icon and the colour class for a tree row.
///
/// Only names the installed Adwaita theme ships, so nothing ever draws as a blank square. The
/// colour carries the language, the way an editor's file icons do; the shape carries the kind.
pub fn icon_for(name: &str, is_dir: bool, open: bool) -> (&'static str, &'static str) {
    if is_dir {
        let icon = if open { "folder-open-symbolic" } else { "folder-symbolic" };
        return (
            icon,
            match name {
                "src" | "lib" | "app" => "ic-source",
                "test" | "tests" | "__tests__" | "spec" => "ic-test",
                ".github" | ".git" | ".vscode" | ".claude" | ".atl" => "ic-config",
                "docs" | "doc" => "ic-doc",
                _ => "ic-folder",
            },
        );
    }

    let lower = name.to_ascii_lowercase();
    // A whole name wins over an extension: `Dockerfile` and `Makefile` have none.
    match lower.as_str() {
        "dockerfile" | "makefile" | "justfile" | "procfile" | "rakefile" => {
            return ("application-x-executable-symbolic", "ic-build");
        }
        "cargo.lock" | "package-lock.json" | "pnpm-lock.yaml" | "yarn.lock" | "poetry.lock" => {
            return ("package-x-generic-symbolic", "ic-lock");
        }
        "license" | "licence" | "notice" => return ("application-certificate-symbolic", "ic-doc"),
        _ => {}
    }
    if lower.starts_with(".env") {
        return ("application-certificate-symbolic", "ic-config");
    }

    let extension = lower.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    match extension {
        "rs" => ("text-x-generic-symbolic", "ic-rust"),
        "ts" | "tsx" | "mts" | "cts" => ("text-x-generic-symbolic", "ic-ts"),
        "js" | "jsx" | "mjs" | "cjs" => ("text-x-generic-symbolic", "ic-js"),
        "py" => ("text-x-generic-symbolic", "ic-python"),
        "go" => ("text-x-generic-symbolic", "ic-go"),
        "rb" => ("text-x-generic-symbolic", "ic-ruby"),
        "java" | "kt" | "kts" | "scala" => ("text-x-generic-symbolic", "ic-jvm"),
        "c" | "h" | "cpp" | "hpp" | "cc" => ("text-x-generic-symbolic", "ic-c"),
        "php" => ("text-x-generic-symbolic", "ic-php"),
        "sh" | "bash" | "zsh" | "fish" => ("application-x-executable-symbolic", "ic-shell"),
        "html" | "htm" | "xml" | "vue" | "svelte" | "astro" => {
            ("text-x-generic-symbolic", "ic-markup")
        }
        "css" | "scss" | "sass" | "less" => ("text-x-generic-symbolic", "ic-css"),
        "json" | "jsonc" => ("text-x-generic-symbolic", "ic-data"),
        "yaml" | "yml" | "toml" | "ini" | "conf" | "cfg" | "editorconfig" => {
            ("emblem-system-symbolic", "ic-config")
        }
        "md" | "mdx" | "rst" | "txt" | "adoc" => ("x-office-document-symbolic", "ic-doc"),
        "sql" => ("x-office-spreadsheet-symbolic", "ic-data"),
        "csv" | "tsv" | "xlsx" => ("x-office-spreadsheet-symbolic", "ic-data"),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "ico" | "svg" | "avif" => {
            ("image-x-generic-symbolic", "ic-image")
        }
        "mp4" | "webm" | "mov" | "mkv" => ("video-x-generic-symbolic", "ic-image"),
        "mp3" | "wav" | "ogg" | "flac" => ("audio-x-generic-symbolic", "ic-image"),
        "ttf" | "otf" | "woff" | "woff2" => ("font-x-generic-symbolic", "ic-image"),
        "zip" | "tar" | "gz" | "xz" | "zst" | "7z" => ("package-x-generic-symbolic", "ic-lock"),
        "lock" => ("package-x-generic-symbolic", "ic-lock"),
        "pdf" => ("x-office-document-symbolic", "ic-doc"),
        _ => ("text-x-generic-symbolic", "ic-plain"),
    }
}

/// The name of a worktree as a person says it: its own folder, under its parent.
pub fn display_name(root: &Path) -> String {
    let name = root.file_name().map(|n| n.to_string_lossy().into_owned());
    match name {
        Some(name) => name,
        None => root.display().to_string(),
    }
}

/// Whether a file is worth opening in the viewer, and why not when it is not.
///
/// Reading a 40 MB log or a PNG into a text widget freezes the window, so size and content are
/// both checked before anything is loaded.
pub fn readable(path: &Path) -> Result<String, String> {
    const LIMIT: u64 = 2 * 1024 * 1024;
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if size > LIMIT {
        return Err(format!("El archivo pesa {} KB; el visor abre hasta 2 MB.", size / 1024));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("No se pudo leer: {e}"))?;
    if bytes.contains(&0) {
        return Err("Es un archivo binario.".to_string());
    }
    String::from_utf8(bytes).map_err(|_| "No es texto UTF-8.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ranking straight from paths, which is what the picker did before the catalog carried
    /// prepared candidates. The tests below compare the prepared path against it.
    fn rank(paths: &[PathBuf], root: &Path, query: &str, limit: usize) -> Vec<PathBuf> {
        let prepared: Vec<Candidate> =
            paths.iter().map(|path| Candidate::new(path.clone(), root)).collect();
        rank_prepared(&prepared, query, limit).into_iter().map(|c| c.path.clone()).collect()
    }

    #[test]
    fn a_folder_opens_and_closes_its_icon() {
        assert_eq!(icon_for("src", true, false).0, "folder-symbolic");
        assert_eq!(icon_for("src", true, true).0, "folder-open-symbolic");
        assert_eq!(icon_for("src", true, false).1, "ic-source");
        assert_eq!(icon_for("whatever", true, false).1, "ic-folder");
    }

    #[test]
    fn the_extension_picks_the_colour() {
        assert_eq!(icon_for("app.rs", false, false).1, "ic-rust");
        assert_eq!(icon_for("App.TSX", false, false).1, "ic-ts", "case does not matter");
        assert_eq!(icon_for("logo.svg", false, false).0, "image-x-generic-symbolic");
        assert_eq!(icon_for("notes", false, false).1, "ic-plain", "no extension is still a file");
    }

    #[test]
    fn a_whole_name_beats_an_extension() {
        assert_eq!(icon_for("Dockerfile", false, false).1, "ic-build");
        assert_eq!(icon_for("Cargo.lock", false, false).1, "ic-lock");
        assert_eq!(icon_for(".env.production", false, false).1, "ic-config");
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hangar-files-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn folders_come_first_and_noise_is_skipped() {
        let dir = scratch("read");
        std::fs::create_dir(dir.join("src")).unwrap();
        std::fs::create_dir(dir.join("node_modules")).unwrap();
        std::fs::create_dir(dir.join(".git")).unwrap();
        std::fs::write(dir.join("README.md"), "x").unwrap();
        std::fs::write(dir.join(".gitignore"), "x").unwrap();

        let names: Vec<String> = read_dir(&dir).into_iter().map(|e| e.name).collect();
        // The folder first, then files by name; `node_modules` and `.git` never appear.
        assert_eq!(names, ["src", ".gitignore", "README.md"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn reads_every_shape_of_status_line() {
        let root = Path::new("/w");
        let text =
            " M src/app.rs\n?? nuevo.txt\nA  agregado.rs\n D borrado.rs\nR  viejo.rs -> nuevo.rs\n";
        let found = parse_status(root, text);
        assert_eq!(found.get(&root.join("src/app.rs")), Some(&Change::Modified));
        assert_eq!(found.get(&root.join("nuevo.txt")), Some(&Change::Untracked));
        assert_eq!(found.get(&root.join("agregado.rs")), Some(&Change::Added));
        assert_eq!(found.get(&root.join("borrado.rs")), Some(&Change::Deleted));
        assert_eq!(
            found.get(&root.join("nuevo.rs")),
            Some(&Change::Added),
            "rename keeps the new name"
        );
    }

    /// The score of one path, the way the picker computes it.
    fn score(needle: &str, shown: &str) -> Option<i32> {
        let candidate = Candidate::new(PathBuf::from(shown), Path::new("/no-such-root"));
        assert_eq!(candidate.shown, shown);
        candidate.score(&needle.to_lowercase())
    }

    #[test]
    fn a_folder_shows_that_something_inside_it_changed() {
        let root = Path::new("/w");
        let changes = HashMap::from([(root.join("src/app.rs"), Change::Modified)]);
        let marks = change_marks(root, &changes);
        assert_eq!(marks.get(&root.join("src")).copied(), Some(Change::Modified));
        assert_eq!(marks.get(&root.join("docs")).copied(), None);
        assert_eq!(marks.get(&root.join("src/app.rs")).copied(), Some(Change::Modified));
        assert_eq!(marks.get(&root.join("src/other.rs")).copied(), None);
    }

    #[test]
    fn a_folder_mark_is_looked_up_by_hash_and_picked_the_same_way_twice() {
        let root = Path::new("/w");
        let changes = HashMap::from([
            (root.join("src/deep/zeta.rs"), Change::Deleted),
            (root.join("src/alpha.rs"), Change::Modified),
        ]);
        let marks = change_marks(root, &changes);
        assert_eq!(marks.get(&root.join("src/alpha.rs")), Some(&Change::Modified));
        assert_eq!(marks.get(&root.join("src/deep/zeta.rs")), Some(&Change::Deleted));
        assert_eq!(marks.get(&root.join("src/deep")), Some(&Change::Deleted));
        // The lowest changed path under a folder gives it its mark, so the letter does not
        // jump between rebuilds the way an arbitrary pick did.
        assert_eq!(marks.get(&root.join("src")), Some(&Change::Modified));
        assert_eq!(marks.get(&root.join("docs")), None);
        assert!(!marks.contains_key(root), "the root has no row to mark");
    }

    #[test]
    fn the_prepared_ranker_answers_what_the_plain_one_answers() {
        let root = Path::new("/w");
        let paths: Vec<PathBuf> =
            ["src/app.rs", "src/explorer.rs", "src/files.rs", "docs/architecture.md", "README.md"]
                .iter()
                .map(|p| root.join(p))
                .collect();
        let prepared: Vec<Candidate> =
            paths.iter().map(|p| Candidate::new(p.clone(), root)).collect();
        for query in ["", "app", "explorer", "rs", "src/f", "ARCH", "zzz"] {
            let plain = rank(&paths, root, query, 3);
            let fast: Vec<PathBuf> =
                rank_prepared(&prepared, query, 3).into_iter().map(|c| c.path.clone()).collect();
            assert_eq!(plain, fast, "query {query:?}");
        }
    }

    #[test]
    fn a_tie_keeps_the_order_the_catalog_had() {
        let root = Path::new("/w");
        let paths: Vec<PathBuf> =
            ["a/x.rs", "b/x.rs", "c/x.rs"].iter().map(|p| root.join(p)).collect();
        assert_eq!(rank(&paths, root, "x.rs", 3), paths);
        let prepared: Vec<Candidate> =
            paths.iter().map(|p| Candidate::new(p.clone(), root)).collect();
        let fast: Vec<PathBuf> =
            rank_prepared(&prepared, "x.rs", 3).into_iter().map(|c| c.path.clone()).collect();
        assert_eq!(fast, paths);
    }

    #[test]
    fn a_candidate_carries_the_string_the_picker_shows() {
        let root = Path::new("/w");
        let candidate = Candidate::new(root.join("src/parser.rs"), root);
        assert_eq!(candidate.shown, "src/parser.rs");
        assert_eq!(candidate.path, root.join("src/parser.rs"));
    }

    #[test]
    fn ranking_never_returns_more_than_the_limit() {
        let root = Path::new("/w");
        let paths: Vec<PathBuf> = (0..50).map(|n| root.join(format!("src/f{n}.rs"))).collect();
        let prepared: Vec<Candidate> =
            paths.iter().map(|p| Candidate::new(p.clone(), root)).collect();
        assert_eq!(rank(&paths, root, "rs", 7).len(), 7);
        assert_eq!(rank_prepared(&prepared, "rs", 7).len(), 7);
    }

    #[test]
    fn fuzzy_matches_a_subsequence_and_refuses_the_rest() {
        assert!(score("aprs", "app/parser.rs").is_some());
        assert_eq!(score("", "cualquier/cosa"), Some(0), "nothing typed matches everything");
        assert!(score("zzz", "app/parser.rs").is_none());
        assert!(score("srap", "src/app.rs").is_some());
        assert!(score("rsap", "src/app.rs").is_none(), "el orden importa");
    }

    #[test]
    fn the_file_name_beats_the_directory_and_consecutive_beats_scattered() {
        let in_name = score("app", "src/app.rs").unwrap();
        let in_dir = score("app", "app/otra/cosa.rs").unwrap();
        assert!(in_name > in_dir, "{in_name} deberia superar a {in_dir}");

        let together = score("parse", "src/parser.rs").unwrap();
        let apart = score("parse", "p/a/r/s/e/x.rs").unwrap();
        assert!(together > apart, "{together} deberia superar a {apart}");
    }

    #[test]
    fn the_score_of_a_path_is_the_same_number_it_always_was() {
        // Pinned so a cheaper scoring pass cannot quietly change the picker's order.
        assert_eq!(score("app", "src/app.rs"), Some(30));
        assert_eq!(score("parse", "src/parser.rs"), Some(47));
        assert_eq!(score("APP", "src/app.rs"), Some(30), "case does not matter");
    }

    #[test]
    fn ranking_puts_the_obvious_answer_first() {
        let root = Path::new("/w");
        let paths: Vec<PathBuf> = ["src/app.rs", "src/explorer.rs", "docs/architecture.md"]
            .iter()
            .map(|p| root.join(p))
            .collect();
        let best = rank(&paths, root, "explorer", 3);
        assert_eq!(best[0], root.join("src/explorer.rs"));
    }

    #[test]
    fn walking_stops_at_the_limit() {
        let dir = scratch("walk");
        std::fs::create_dir(dir.join("sub")).unwrap();
        for i in 0..10 {
            std::fs::write(dir.join(format!("f{i}.txt")), "x").unwrap();
            std::fs::write(dir.join("sub").join(format!("g{i}.txt")), "x").unwrap();
        }
        assert_eq!(walk(&dir, 5).len(), 5);
        assert_eq!(walk(&dir, 100).len(), 20);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn refuses_what_the_viewer_should_not_open() {
        let dir = scratch("read2");
        let text = dir.join("ok.txt");
        std::fs::write(&text, "hola").unwrap();
        assert_eq!(readable(&text).unwrap(), "hola");

        let binary = dir.join("bin");
        std::fs::write(&binary, [0u8, 1, 2, 3]).unwrap();
        assert!(readable(&binary).unwrap_err().contains("binario"));

        let big = dir.join("big.txt");
        std::fs::write(&big, vec![b'x'; 3 * 1024 * 1024]).unwrap();
        assert!(readable(&big).unwrap_err().contains("2 MB"));

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
