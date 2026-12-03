use std::path::{Path, PathBuf};

/// One matching line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub path: PathBuf,
    pub line: u32,
    pub column: u32,
    pub text: String,
}

/// What to look for and how.
#[derive(Clone, Debug, Default)]
pub struct Query {
    pub needle: String,
    pub case_sensitive: bool,
    pub regex: bool,
    pub whole_word: bool,
    /// A folder under the root, when the search was asked for from the tree.
    pub inside: Option<PathBuf>,
    /// A glob such as `*.rs`, passed straight to ripgrep.
    pub include: String,
}

/// What a finished search produced.
pub struct Results {
    pub hits: Vec<Hit>,
    /// True when the search stopped at the limit, so the count can say "más de".
    pub truncated: bool,
}

/// Runs the search. Blocking: call it from a worker thread, never from the main loop.
///
/// ripgrep when the machine has it, `git grep` otherwise. Both already skip binaries, honour
/// `.gitignore` and print `path:line:column:text`, so one parser reads either. Writing the
/// walk here instead would be slower and would have to relearn both of those rules.
pub fn run(root: &Path, query: &Query, limit: usize) -> Result<Results, String> {
    if query.needle.trim().is_empty() {
        return Ok(Results { hits: Vec::new(), truncated: false });
    }
    let scope = query.inside.as_ref().map(|inside| {
        let relative = inside.strip_prefix(root).unwrap_or(inside);
        if relative.as_os_str().is_empty() { PathBuf::from(".") } else { relative.to_path_buf() }
    });
    let include = query.include.trim();

    let mut command = match ripgrep() {
        Some(program) => {
            let mut command = crate::platform::command(program);
            command.args([
                "--line-number",
                "--column",
                "--no-heading",
                "--color",
                "never",
                "--max-columns",
                "400",
                "--max-columns-preview",
            ]);
            command.arg(if query.case_sensitive { "--case-sensitive" } else { "--ignore-case" });
            if !query.regex {
                command.arg("--fixed-strings");
            }
            if query.whole_word {
                command.arg("--word-regexp");
            }
            if !include.is_empty() {
                command.args(["--glob", include]);
            }
            command.arg("--").arg(&query.needle);
            if let Some(scope) = &scope {
                command.arg(scope);
            }
            command
        }
        None => {
            let mut command = crate::platform::command("git");
            // `-I` leaves binaries alone and `--untracked` reaches a file the agent just
            // wrote, which is exactly the file worth finding.
            command.args(["grep", "--no-color", "-n", "--column", "-I", "--untracked"]);
            if !query.case_sensitive {
                command.arg("-i");
            }
            command.arg(if query.regex { "-E" } else { "-F" });
            if query.whole_word {
                command.arg("-w");
            }
            command.args(["-e", &query.needle, "--"]);
            match (&scope, include.is_empty()) {
                (Some(scope), true) => {
                    command.arg(scope);
                }
                (Some(scope), false) => {
                    command.arg(scope.join(include));
                }
                (None, false) => {
                    command.arg(include);
                }
                (None, true) => {}
            }
            command
        }
    };
    command.current_dir(root);

    let out = command.output().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => {
            "No encontré ni `rg` ni `git` para buscar en los archivos.".to_string()
        }
        _ => format!("No se pudo buscar: {e}"),
    })?;
    // Both tools exit 1 when they simply found nothing, which is not a failure.
    if !out.status.success() && out.status.code() != Some(1) {
        let message = String::from_utf8_lossy(&out.stderr).trim().to_string();
        if !message.is_empty() {
            return Err(message);
        }
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut hits = Vec::new();
    let mut truncated = false;
    for line in text.lines() {
        if hits.len() >= limit {
            truncated = true;
            break;
        }
        if let Some(hit) = parse_hit(line, root) {
            hits.push(hit);
        }
    }
    Ok(Results { hits, truncated })
}

/// A real `rg` on the path. The name is often a shell function wrapping something else, which
/// a spawned process cannot call, so only an executable file counts.
fn ripgrep() -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join("rg"))
        .find(|candidate| std::fs::metadata(candidate).map(|m| m.is_file()).unwrap_or(false))
}

/// Reads one `path:line:column:text` line.
///
/// The path can hold colons, so the split is the first `:<digits>:<digits>:` from the left
/// rather than a count of separators.
pub fn parse_hit(line: &str, root: &Path) -> Option<Hit> {
    let mut at = 0;
    while let Some(next) = line[at..].find(':') {
        let colon = at + next;
        let rest = &line[colon + 1..];
        if let Some((number, after)) = take_number(rest)
            && let Some(after) = after.strip_prefix(':')
            && let Some((column, after)) = take_number(after)
            && let Some(text) = after.strip_prefix(':')
        {
            let path = &line[..colon];
            if path.is_empty() {
                return None;
            }
            return Some(Hit {
                path: root.join(path),
                line: number,
                column,
                text: text.trim_end().to_string(),
            });
        }
        at = colon + 1;
    }
    None
}

fn take_number(text: &str) -> Option<(u32, &str)> {
    let end = text.find(|c: char| !c.is_ascii_digit()).unwrap_or(text.len());
    if end == 0 {
        return None;
    }
    text[..end].parse().ok().map(|number| (number, &text[end..]))
}

/// Groups hits by file, keeping the order ripgrep returned them in.
pub fn group(hits: &[Hit]) -> Vec<(PathBuf, Vec<Hit>)> {
    let mut grouped: Vec<(PathBuf, Vec<Hit>)> = Vec::new();
    for hit in hits {
        match grouped.last_mut() {
            Some((path, found)) if path == &hit.path => found.push(hit.clone()),
            _ => grouped.push((hit.path.clone(), vec![hit.clone()])),
        }
    }
    grouped
}

/// Where the match sits in the line, as character offsets, for highlighting it.
///
/// ripgrep counts the column in bytes; a label counts in characters, and a line with an accent
/// in it before the match would otherwise highlight the wrong span.
pub fn highlight_span(text: &str, byte_column: u32, needle_len: usize) -> Option<(usize, usize)> {
    let start_byte = (byte_column as usize).checked_sub(1)?;
    if start_byte > text.len() || !text.is_char_boundary(start_byte) {
        return None;
    }
    let start = text[..start_byte].chars().count();
    let end_byte = (start_byte + needle_len).min(text.len());
    if !text.is_char_boundary(end_byte) {
        return None;
    }
    Some((start, text[..end_byte].chars().count()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_plain_match() {
        let hit = parse_hit("src/app.rs:120:9:    let x = 1;", Path::new("/w")).unwrap();
        assert_eq!(hit.path, PathBuf::from("/w/src/app.rs"));
        assert_eq!(hit.line, 120);
        assert_eq!(hit.column, 9);
        assert_eq!(hit.text, "    let x = 1;");
    }

    #[test]
    fn a_colon_in_the_text_does_not_confuse_it() {
        let hit = parse_hit("src/app.rs:7:1:url: https://x/y:2", Path::new("/w")).unwrap();
        assert_eq!(hit.line, 7);
        assert_eq!(hit.text, "url: https://x/y:2");
    }

    #[test]
    fn a_colon_in_the_path_is_survived() {
        let hit = parse_hit("odd/a:b/file.rs:3:2:body", Path::new("/w")).unwrap();
        assert_eq!(hit.path, PathBuf::from("/w/odd/a:b/file.rs"));
        assert_eq!(hit.line, 3);
    }

    #[test]
    fn anything_that_is_not_a_match_line_is_skipped() {
        assert!(parse_hit("", Path::new("/w")).is_none());
        assert!(parse_hit("some binary file matches", Path::new("/w")).is_none());
        assert!(parse_hit(":1:1:text", Path::new("/w")).is_none(), "no path");
    }

    #[test]
    fn hits_group_by_file_in_order() {
        let hits = vec![
            Hit { path: "/w/a".into(), line: 1, column: 1, text: "x".into() },
            Hit { path: "/w/a".into(), line: 9, column: 1, text: "y".into() },
            Hit { path: "/w/b".into(), line: 2, column: 1, text: "z".into() },
        ];
        let grouped = group(&hits);
        assert_eq!(grouped.len(), 2);
        assert_eq!(grouped[0].0, PathBuf::from("/w/a"));
        assert_eq!(grouped[0].1.len(), 2);
        assert_eq!(grouped[1].1.len(), 1);
    }

    #[test]
    fn the_highlight_counts_characters_not_bytes() {
        // "ñ" is two bytes, so ripgrep's byte column 6 is character 4.
        assert_eq!(highlight_span("añb cd", 6, 2), Some((4, 6)));
        assert_eq!(highlight_span("abc", 1, 2), Some((0, 2)));
        assert_eq!(highlight_span("abc", 99, 2), None, "past the end");
    }
}
