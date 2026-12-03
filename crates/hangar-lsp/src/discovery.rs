//! Which language server reads which file, and whether it is installed.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The language of one file, which is the `languageId` sent when it is opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Language {
    TypeScript,
    TypeScriptReact,
    JavaScript,
    JavaScriptReact,
    Rust,
    Python,
    Go,
    Json,
    Css,
    Html,
}

impl Language {
    /// The language of a path by its extension, or `None` for a file no server reads.
    pub fn of(path: &Path) -> Option<Language> {
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();
        Some(match extension.as_str() {
            "ts" | "mts" | "cts" => Language::TypeScript,
            "tsx" => Language::TypeScriptReact,
            "js" | "mjs" | "cjs" => Language::JavaScript,
            "jsx" => Language::JavaScriptReact,
            "rs" => Language::Rust,
            "py" | "pyi" => Language::Python,
            "go" => Language::Go,
            "json" | "jsonc" => Language::Json,
            "css" | "scss" | "less" => Language::Css,
            "html" | "htm" => Language::Html,
            _ => return None,
        })
    }

    pub fn id(self) -> &'static str {
        match self {
            Language::TypeScript => "typescript",
            Language::TypeScriptReact => "typescriptreact",
            Language::JavaScript => "javascript",
            Language::JavaScriptReact => "javascriptreact",
            Language::Rust => "rust",
            Language::Python => "python",
            Language::Go => "go",
            Language::Json => "json",
            Language::Css => "css",
            Language::Html => "html",
        }
    }

    /// The server that reads this language. TypeScript and JavaScript share one, so a `.ts`
    /// file importing a `.js` one is answered by the same process.
    pub fn server(self) -> ServerKind {
        match self {
            Language::TypeScript
            | Language::TypeScriptReact
            | Language::JavaScript
            | Language::JavaScriptReact => ServerKind::TypeScript,
            Language::Rust => ServerKind::Rust,
            Language::Python => ServerKind::Python,
            Language::Go => ServerKind::Go,
            Language::Json => ServerKind::Json,
            Language::Css => ServerKind::Css,
            Language::Html => ServerKind::Html,
        }
    }
}

/// One kind of server process. A worktree runs at most one of each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ServerKind {
    TypeScript,
    Rust,
    Python,
    Go,
    Json,
    Css,
    Html,
}

/// The commands tried for a kind, in order, each with its arguments.
struct Candidate {
    program: &'static str,
    args: &'static [&'static str],
}

impl ServerKind {
    fn candidates(self) -> &'static [Candidate] {
        match self {
            ServerKind::TypeScript => {
                &[Candidate { program: "typescript-language-server", args: &["--stdio"] }]
            }
            ServerKind::Rust => &[Candidate { program: "rust-analyzer", args: &[] }],
            ServerKind::Python => &[
                Candidate { program: "pyright-langserver", args: &["--stdio"] },
                Candidate { program: "pylsp", args: &[] },
            ],
            ServerKind::Go => &[Candidate { program: "gopls", args: &[] }],
            ServerKind::Json => {
                &[Candidate { program: "vscode-json-language-server", args: &["--stdio"] }]
            }
            ServerKind::Css => {
                &[Candidate { program: "vscode-css-language-server", args: &["--stdio"] }]
            }
            ServerKind::Html => {
                &[Candidate { program: "vscode-html-language-server", args: &["--stdio"] }]
            }
        }
    }

    /// The command that installs the first candidate, shown when none is found.
    pub fn install_hint(self) -> &'static str {
        match self {
            // TypeScript 7 is the native compiler and ships no `tsserver`, which the server wraps.
            ServerKind::TypeScript => "npm install -g typescript-language-server typescript@6",
            ServerKind::Rust => "rustup component add rust-analyzer",
            ServerKind::Python => "npm install -g pyright",
            ServerKind::Go => "go install golang.org/x/tools/gopls@latest",
            ServerKind::Json | ServerKind::Css | ServerKind::Html => {
                "npm install -g vscode-langservers-extracted"
            }
        }
    }

    pub fn name(self) -> &'static str {
        self.candidates()[0].program
    }
}

/// A server found on this machine, ready to start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerSpec {
    pub kind: ServerKind,
    pub program: PathBuf,
    pub args: Vec<String>,
}

/// Why a server could not be found: what was looked for and how to get it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotInstalled {
    pub kind: ServerKind,
    pub looked_for: Vec<&'static str>,
    pub hint: &'static str,
}

impl std::fmt::Display for NotInstalled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} is not installed (looked for {} on PATH); install it with `{}`",
            self.kind.name(),
            self.looked_for.join(", "),
            self.hint
        )
    }
}

/// Finds the server for a kind on `PATH`.
pub fn find(kind: ServerKind) -> Result<ServerSpec, NotInstalled> {
    find_in(kind, std::env::var_os("PATH").as_ref(), std::env::var_os("PATHEXT").as_ref())
}

/// `find` with the search path given, so tests do not depend on the machine.
pub fn find_in(
    kind: ServerKind,
    path: Option<&OsString>,
    pathext: Option<&OsString>,
) -> Result<ServerSpec, NotInstalled> {
    let dirs: Vec<PathBuf> = path.map(|p| std::env::split_paths(p).collect()).unwrap_or_default();
    // npm installs `typescript-language-server.cmd` on Windows, so the extensions matter.
    let extensions: Vec<String> = if cfg!(windows) {
        pathext
            .and_then(|p| p.to_str())
            .unwrap_or(".COM;.EXE;.BAT;.CMD")
            .split(';')
            .filter(|e| !e.is_empty())
            .map(str::to_ascii_lowercase)
            .collect()
    } else {
        Vec::new()
    };
    for candidate in kind.candidates() {
        for dir in &dirs {
            let plain = dir.join(candidate.program);
            if !cfg!(windows) && plain.is_file() {
                return Ok(spec(kind, plain, candidate));
            }
            for extension in &extensions {
                let with = dir.join(format!("{}{extension}", candidate.program));
                if with.is_file() {
                    return Ok(spec(kind, with, candidate));
                }
            }
        }
    }
    Err(NotInstalled {
        kind,
        looked_for: kind.candidates().iter().map(|c| c.program).collect(),
        hint: kind.install_hint(),
    })
}

fn spec(kind: ServerKind, program: PathBuf, candidate: &Candidate) -> ServerSpec {
    ServerSpec { kind, program, args: candidate.args.iter().map(|a| a.to_string()).collect() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extensions_map_to_languages_and_shared_servers() {
        assert_eq!(Language::of(Path::new("a/b.component.TS")), Some(Language::TypeScript));
        assert_eq!(Language::of(Path::new("x.tsx")).map(Language::id), Some("typescriptreact"));
        assert_eq!(Language::of(Path::new("lib.rs")).map(Language::server), Some(ServerKind::Rust));
        assert_eq!(
            Language::of(Path::new("index.mjs")).map(Language::server),
            Some(ServerKind::TypeScript)
        );
        assert_eq!(Language::of(Path::new("README")), None);
        assert_eq!(Language::of(Path::new("notes.md")), None);
    }

    #[test]
    fn a_missing_server_says_what_was_looked_for_and_how_to_install_it() {
        let empty = std::env::temp_dir().join("hangar-lsp-no-such-dir");
        let path = std::env::join_paths([empty]).unwrap();
        let missing = find_in(ServerKind::Python, Some(&path), None).unwrap_err();
        assert_eq!(missing.looked_for, ["pyright-langserver", "pylsp"]);
        let text = missing.to_string();
        assert!(text.contains("pyright-langserver is not installed"), "{text}");
        assert!(text.contains("npm install -g pyright"), "{text}");
        assert!(find_in(ServerKind::Rust, None, None).is_err(), "no PATH finds nothing");
    }

    #[test]
    fn a_server_on_the_path_is_found_with_its_arguments() {
        let dir = std::env::temp_dir().join(format!("hangar-lsp-find-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let name = if cfg!(windows) { "pylsp.cmd" } else { "pylsp" };
        std::fs::write(dir.join(name), "").unwrap();
        let path = std::env::join_paths([&dir]).unwrap();
        let ext = OsString::from(".EXE;.CMD");
        let found = find_in(ServerKind::Python, Some(&path), Some(&ext)).unwrap();
        assert_eq!(
            found.program,
            dir.join(name),
            "the second candidate is used when the first is missing"
        );
        assert!(found.args.is_empty());
        let ts = std::env::temp_dir().join(format!("hangar-lsp-ts-{}", std::process::id()));
        std::fs::create_dir_all(&ts).unwrap();
        let ts_name = if cfg!(windows) {
            "typescript-language-server.cmd"
        } else {
            "typescript-language-server"
        };
        std::fs::write(ts.join(ts_name), "").unwrap();
        let ts_path = std::env::join_paths([&ts]).unwrap();
        let found = find_in(ServerKind::TypeScript, Some(&ts_path), Some(&ext)).unwrap();
        assert_eq!(found.args, ["--stdio"]);
        std::fs::remove_dir_all(&dir).unwrap();
        std::fs::remove_dir_all(&ts).unwrap();
    }
}
