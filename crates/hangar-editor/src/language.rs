//! The languages the editor colours, found from a file's name, with what each needs: its
//! tree-sitter grammar and query, and how a comment is written.

use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lang {
    Rust,
    TypeScript,
    Tsx,
    JavaScript,
    Json,
    Html,
    Css,
    Scss,
    Markdown,
    Yaml,
    Toml,
    Python,
    Bash,
    Plain,
}

/// How a line is commented out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Comment {
    Line(&'static str),
    Block(&'static str, &'static str),
}

impl Lang {
    pub const ALL: [Lang; 13] = [
        Lang::Rust,
        Lang::TypeScript,
        Lang::Tsx,
        Lang::JavaScript,
        Lang::Json,
        Lang::Html,
        Lang::Css,
        Lang::Scss,
        Lang::Markdown,
        Lang::Yaml,
        Lang::Toml,
        Lang::Python,
        Lang::Bash,
    ];

    pub fn from_path(path: &Path) -> Lang {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_lowercase();
        // `.env` reads as shell, as the GTK editor does.
        if name == ".env" || name.starts_with(".env.") || name == ".bashrc" || name == ".zshrc" {
            return Lang::Bash;
        }
        if name == "cargo.lock" {
            return Lang::Toml;
        }
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_lowercase();
        match ext.as_str() {
            "rs" => Lang::Rust,
            "ts" | "mts" | "cts" => Lang::TypeScript,
            "tsx" => Lang::Tsx,
            "js" | "mjs" | "cjs" | "jsx" => Lang::JavaScript,
            "json" | "jsonc" | "json5" => Lang::Json,
            "html" | "htm" | "xhtml" | "vue" | "svelte" => Lang::Html,
            "css" => Lang::Css,
            "scss" | "sass" | "less" => Lang::Scss,
            "md" | "markdown" | "mdx" => Lang::Markdown,
            "yml" | "yaml" => Lang::Yaml,
            "toml" => Lang::Toml,
            "py" | "pyi" | "pyw" => Lang::Python,
            "sh" | "bash" | "zsh" => Lang::Bash,
            _ => Lang::Plain,
        }
    }

    /// The name in the status bar.
    pub fn name(self) -> &'static str {
        match self {
            Lang::Rust => "Rust",
            Lang::TypeScript => "TypeScript",
            Lang::Tsx => "TypeScript JSX",
            Lang::JavaScript => "JavaScript",
            Lang::Json => "JSON",
            Lang::Html => "HTML",
            Lang::Css => "CSS",
            Lang::Scss => "SCSS",
            Lang::Markdown => "Markdown",
            Lang::Yaml => "YAML",
            Lang::Toml => "TOML",
            Lang::Python => "Python",
            Lang::Bash => "Shell",
            Lang::Plain => "Texto",
        }
    }

    pub fn comment(self) -> Option<Comment> {
        Some(match self {
            Lang::Rust | Lang::TypeScript | Lang::Tsx | Lang::JavaScript | Lang::Scss => {
                Comment::Line("//")
            }
            Lang::Python | Lang::Bash | Lang::Yaml | Lang::Toml => Comment::Line("#"),
            Lang::Html | Lang::Markdown => Comment::Block("<!--", "-->"),
            Lang::Css => Comment::Block("/*", "*/"),
            Lang::Json | Lang::Plain => return None,
        })
    }

    /// The grammar and the highlight query, TypeScript's own patterns before the JavaScript
    /// ones they extend, since the first pattern to match a node decides its colour.
    pub(crate) fn grammar(self) -> Option<(tree_sitter::Language, String)> {
        let js = || {
            format!(
                "{}\n{}",
                tree_sitter_javascript::JSX_HIGHLIGHT_QUERY,
                tree_sitter_javascript::HIGHLIGHT_QUERY
            )
        };
        Some(match self {
            Lang::Rust => {
                (tree_sitter_rust::LANGUAGE.into(), tree_sitter_rust::HIGHLIGHTS_QUERY.into())
            }
            Lang::TypeScript => (
                tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
                format!(
                    "{}\n{}",
                    tree_sitter_typescript::HIGHLIGHTS_QUERY,
                    tree_sitter_javascript::HIGHLIGHT_QUERY
                ),
            ),
            Lang::Tsx => (
                tree_sitter_typescript::LANGUAGE_TSX.into(),
                format!("{}\n{}", tree_sitter_typescript::HIGHLIGHTS_QUERY, js()),
            ),
            Lang::JavaScript => (tree_sitter_javascript::LANGUAGE.into(), js()),
            Lang::Json => {
                (tree_sitter_json::LANGUAGE.into(), tree_sitter_json::HIGHLIGHTS_QUERY.into())
            }
            Lang::Html => {
                (tree_sitter_html::LANGUAGE.into(), tree_sitter_html::HIGHLIGHTS_QUERY.into())
            }
            // SCSS is close enough to CSS for colours: variables and nesting read as CSS.
            Lang::Css | Lang::Scss => {
                (tree_sitter_css::LANGUAGE.into(), tree_sitter_css::HIGHLIGHTS_QUERY.into())
            }
            Lang::Markdown => {
                (tree_sitter_md::LANGUAGE.into(), tree_sitter_md::HIGHLIGHT_QUERY_BLOCK.into())
            }
            Lang::Yaml => {
                (tree_sitter_yaml::LANGUAGE.into(), tree_sitter_yaml::HIGHLIGHTS_QUERY.into())
            }
            Lang::Toml => {
                (tree_sitter_toml_ng::LANGUAGE.into(), tree_sitter_toml_ng::HIGHLIGHTS_QUERY.into())
            }
            Lang::Python => {
                (tree_sitter_python::LANGUAGE.into(), tree_sitter_python::HIGHLIGHTS_QUERY.into())
            }
            Lang::Bash => {
                (tree_sitter_bash::LANGUAGE.into(), tree_sitter_bash::HIGHLIGHT_QUERY.into())
            }
            Lang::Plain => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_come_from_the_file_name() {
        assert_eq!(Lang::from_path(Path::new("src/main.rs")), Lang::Rust);
        assert_eq!(Lang::from_path(Path::new("app/Cart.TSX")), Lang::Tsx);
        assert_eq!(Lang::from_path(Path::new(".env.local")), Lang::Bash);
        assert_eq!(Lang::from_path(Path::new("Cargo.lock")), Lang::Toml);
        assert_eq!(Lang::from_path(Path::new("notes")), Lang::Plain);
    }
}
