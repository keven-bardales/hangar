//! The colours the editor and the diff views draw with, read from hangar-next's brand tokens so
//! the editor never carries a palette of its own.

use anyhow_free::Error;
use iced::Color;

/// The brand tokens hangar-next ships; the host may pass its own copy instead.
pub const BUNDLED_TOKENS: &str = include_str!("../../hangar-next/brand/tokens.toml");

/// What a highlighted piece of code is, from the capture names of the tree-sitter queries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Style {
    Plain,
    Keyword,
    String,
    Function,
    Type,
    Number,
    Constant,
    Comment,
    Property,
    Variable,
    Operator,
    Punctuation,
    Tag,
    Attribute,
    Heading,
    Link,
    Escape,
}

impl Style {
    /// The style of a capture name such as `function.method` or `string.special`, by its first
    /// part, the way the tree-sitter highlight convention reads them.
    pub fn from_capture(name: &str) -> Option<Style> {
        let head = name.split('.').next().unwrap_or(name);
        Some(match head {
            "keyword" | "conditional" | "repeat" | "include" | "exception" | "storageclass" => {
                Style::Keyword
            }
            "string" | "character" if name == "string.escape" => Style::Escape,
            "string" | "character" => Style::String,
            "escape" => Style::Escape,
            "function" | "method" => Style::Function,
            "constructor" | "type" | "module" | "namespace" => Style::Type,
            "number" | "float" | "boolean" => Style::Number,
            "constant" => Style::Constant,
            "comment" => Style::Comment,
            "property" | "field" | "label" => Style::Property,
            "variable" if name == "variable.builtin" => Style::Keyword,
            "variable" | "parameter" => Style::Variable,
            "operator" => Style::Operator,
            "punctuation" => match name {
                "punctuation.special" => Style::Operator,
                _ => Style::Punctuation,
            },
            "tag" => Style::Tag,
            "attribute" => Style::Attribute,
            "text" | "markup" => match name {
                "text.title" | "markup.heading" => Style::Heading,
                "text.uri" | "text.reference" | "markup.link" | "markup.link.url" => Style::Link,
                "text.literal" | "markup.raw" | "markup.raw.block" => Style::String,
                _ => return None,
            },
            "embedded" => Style::Plain,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SyntaxColors {
    pub plain: Color,
    pub keyword: Color,
    pub string: Color,
    pub function: Color,
    pub ty: Color,
    pub number: Color,
    pub comment: Color,
    pub property: Color,
    pub operator: Color,
    pub punctuation: Color,
    pub tag: Color,
}

/// Everything the views paint with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub bg: Color,
    pub panel: Color,
    pub elevated: Color,
    pub hover: Color,
    pub selected: Color,
    pub border_subtle: Color,
    pub border: Color,
    pub border_strong: Color,
    pub focus: Color,
    pub text: Color,
    pub text_secondary: Color,
    pub text_tertiary: Color,
    pub text_disabled: Color,
    pub accent: Color,
    pub accent_soft: Color,
    pub danger: Color,
    pub warning: Color,
    pub ok: Color,
    pub selection: Color,
    pub cursor: Color,
    pub find_match: Color,
    pub hunk_bg: Color,
    pub added_bg: Color,
    pub added_fg: Color,
    pub added_word: Color,
    pub removed_bg: Color,
    pub removed_fg: Color,
    pub removed_word: Color,
    pub syntax: SyntaxColors,
}

impl Theme {
    pub fn color(&self, style: Style) -> Color {
        let s = &self.syntax;
        match style {
            Style::Plain | Style::Variable => s.plain,
            Style::Keyword => s.keyword,
            Style::String => s.string,
            Style::Function => s.function,
            Style::Type => s.ty,
            Style::Number | Style::Constant | Style::Escape => s.number,
            Style::Comment => s.comment,
            Style::Property | Style::Attribute => s.property,
            Style::Operator => s.operator,
            Style::Punctuation => s.punctuation,
            Style::Tag | Style::Heading => s.tag,
            Style::Link => s.function,
        }
    }

    /// The bundled tokens' theme, `dark` or `light`; anything else reads as dark.
    pub fn bundled(name: &str) -> Theme {
        // The bundled file is checked by a test, so the fallback only covers a broken build.
        Theme::from_tokens(BUNDLED_TOKENS, name).unwrap_or_else(|_| Theme::fallback())
    }

    /// Reads one theme of a tokens.toml text.
    pub fn from_tokens(text: &str, name: &str) -> Result<Theme, Error> {
        let doc: toml::Table = text.parse().map_err(|e| Error(format!("tokens.toml: {e}")))?;
        let name = if name == "light" { "light" } else { "dark" };
        let theme = doc
            .get("theme")
            .and_then(|t| t.get(name))
            .ok_or_else(|| Error(format!("tokens.toml has no theme.{name}")))?;
        let get = |path: &str| -> Result<Color, Error> {
            let mut value = theme;
            for part in path.split('.') {
                value = value.get(part).ok_or_else(|| Error(format!("missing {name}.{path}")))?;
            }
            value
                .as_str()
                .and_then(parse_hex)
                .ok_or_else(|| Error(format!("{name}.{path} is not a colour")))
        };
        let ansi: Vec<Color> = theme
            .get("terminal")
            .and_then(|t| t.get("ansi"))
            .and_then(|a| a.as_array())
            .map(|a| a.iter().filter_map(|v| v.as_str().and_then(parse_hex)).collect())
            .unwrap_or_default();
        if ansi.len() < 16 {
            return Err(Error(format!("{name}.terminal.ansi needs 16 colours")));
        }
        let dark = name == "dark";
        // DESIGN.md: keywords magenta, strings green, functions blue, types cyan, numbers yellow,
        // comments bright black; the dark theme takes the brighter half of the palette.
        let pick = |normal: usize| if dark { ansi[normal + 8] } else { ansi[normal] };
        let text_primary = get("text.primary")?;
        let added_fg = get("diff.added_fg")?;
        let removed_fg = get("diff.removed_fg")?;
        Ok(Theme {
            bg: get("bg.base")?,
            panel: get("bg.panel")?,
            elevated: get("bg.elevated")?,
            hover: get("bg.hover")?,
            selected: get("bg.selected")?,
            border_subtle: get("border.subtle")?,
            border: get("border.default")?,
            border_strong: get("border.strong")?,
            focus: get("border.focus")?,
            text: text_primary,
            text_secondary: get("text.secondary")?,
            text_tertiary: get("text.tertiary")?,
            text_disabled: get("text.disabled")?,
            accent: get("accent.default")?,
            accent_soft: get("accent.soft")?,
            danger: get("status.danger")?,
            warning: get("state.needs")?,
            ok: get("state.working")?,
            selection: get("terminal.selection")?,
            cursor: get("terminal.cursor")?,
            find_match: with_alpha(get("state.needs")?, 0.28),
            hunk_bg: get("diff.hunk_bg")?,
            added_bg: get("diff.added_bg")?,
            added_fg,
            added_word: with_alpha(added_fg, 0.22),
            removed_bg: get("diff.removed_bg")?,
            removed_fg,
            removed_word: with_alpha(removed_fg, 0.22),
            syntax: SyntaxColors {
                plain: get("terminal.foreground")?,
                keyword: pick(5),
                string: pick(2),
                function: pick(4),
                ty: pick(6),
                number: pick(3),
                comment: if dark { ansi[8] } else { get("text.tertiary")? },
                property: get("text.secondary")?,
                operator: get("text.secondary")?,
                punctuation: get("text.tertiary")?,
                tag: pick(1),
            },
        })
    }

    fn fallback() -> Theme {
        let grey = Color::from_rgb8(0xA8, 0xA8, 0xA8);
        let text = Color::from_rgb8(0xED, 0xED, 0xED);
        Theme {
            bg: Color::from_rgb8(0x12, 0x12, 0x12),
            panel: Color::from_rgb8(0x17, 0x17, 0x17),
            elevated: Color::from_rgb8(0x1E, 0x1E, 0x1E),
            hover: Color::from_rgb8(0x24, 0x24, 0x24),
            selected: Color::from_rgb8(0x2B, 0x2B, 0x2B),
            border_subtle: Color::from_rgb8(0x1F, 0x1F, 0x1F),
            border: Color::from_rgb8(0x2B, 0x2B, 0x2B),
            border_strong: Color::from_rgb8(0x3D, 0x3D, 0x3D),
            focus: Color::from_rgb8(0x3B, 0x82, 0xF6),
            text,
            text_secondary: grey,
            text_tertiary: Color::from_rgb8(0x96, 0x96, 0x96),
            text_disabled: Color::from_rgb8(0x5C, 0x5C, 0x5C),
            accent: Color::from_rgb8(0x3B, 0x82, 0xF6),
            accent_soft: with_alpha(Color::from_rgb8(0x3B, 0x82, 0xF6), 0.14),
            danger: Color::from_rgb8(0xF8, 0x71, 0x71),
            warning: Color::from_rgb8(0xF2, 0xB8, 0x4B),
            ok: Color::from_rgb8(0x4F, 0xD1, 0x8B),
            selection: Color::from_rgb8(0x3A, 0x40, 0x4D),
            cursor: Color::from_rgb8(0xB4, 0xCB, 0xFF),
            find_match: with_alpha(Color::from_rgb8(0xF2, 0xB8, 0x4B), 0.28),
            hunk_bg: with_alpha(Color::from_rgb8(0x3B, 0x82, 0xF6), 0.08),
            added_bg: with_alpha(Color::from_rgb8(0x4F, 0xD1, 0x8B), 0.1),
            added_fg: Color::from_rgb8(0x84, 0xE6, 0xB4),
            added_word: with_alpha(Color::from_rgb8(0x84, 0xE6, 0xB4), 0.22),
            removed_bg: with_alpha(Color::from_rgb8(0xF8, 0x71, 0x71), 0.1),
            removed_fg: Color::from_rgb8(0xFF, 0x9A, 0x94),
            removed_word: with_alpha(Color::from_rgb8(0xFF, 0x9A, 0x94), 0.22),
            syntax: SyntaxColors {
                plain: text,
                keyword: grey,
                string: grey,
                function: grey,
                ty: grey,
                number: grey,
                comment: grey,
                property: grey,
                operator: grey,
                punctuation: grey,
                tag: grey,
            },
        }
    }
}

pub fn with_alpha(color: Color, alpha: f32) -> Color {
    Color { a: alpha, ..color }
}

/// `#RRGGBB` or `#RRGGBBAA`.
pub fn parse_hex(text: &str) -> Option<Color> {
    let hex = text.strip_prefix('#')?;
    let byte = |at: usize| u8::from_str_radix(hex.get(at..at + 2)?, 16).ok();
    match hex.len() {
        6 => Some(Color::from_rgb8(byte(0)?, byte(2)?, byte(4)?)),
        8 => Some(Color::from_rgba8(byte(0)?, byte(2)?, byte(4)?, f32::from(byte(6)?) / 255.0)),
        _ => None,
    }
}

/// A small error type, so the crate does not pull `anyhow` for a handful of messages.
mod anyhow_free {
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Error(pub String);

    impl std::fmt::Display for Error {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str(&self.0)
        }
    }

    impl std::error::Error for Error {}
}

pub use anyhow_free::Error as ThemeError;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_bundled_themes_read_and_differ() {
        let dark = Theme::from_tokens(BUNDLED_TOKENS, "dark").expect("dark theme");
        let light = Theme::from_tokens(BUNDLED_TOKENS, "light").expect("light theme");
        assert_eq!(dark.bg, Color::from_rgb8(0x12, 0x12, 0x12));
        assert_ne!(dark.bg, light.bg);
        assert_eq!(dark.syntax.keyword, Color::from_rgb8(0xDB, 0xBD, 0xFF));
    }

    #[test]
    fn the_fallback_wears_the_same_black_as_the_bundled_dark_theme() {
        let dark = Theme::from_tokens(BUNDLED_TOKENS, "dark").expect("dark theme");
        let fallback = Theme::fallback();
        assert_eq!(
            (fallback.bg, fallback.panel, fallback.elevated, fallback.selected),
            (dark.bg, dark.panel, dark.elevated, dark.selected)
        );
        assert_eq!((fallback.text, fallback.text_tertiary), (dark.text, dark.text_tertiary));
        assert_eq!((fallback.accent, fallback.cursor), (dark.accent, dark.cursor));
    }

    #[test]
    fn capture_names_map_by_their_first_part() {
        assert_eq!(Style::from_capture("function.method"), Some(Style::Function));
        assert_eq!(Style::from_capture("constructor"), Some(Style::Type));
        assert_eq!(Style::from_capture("string.escape"), Some(Style::Escape));
        assert_eq!(Style::from_capture("local.definition"), None);
    }

    #[test]
    fn hex_colours_with_and_without_alpha() {
        assert_eq!(parse_hex("#FF0000"), Some(Color::from_rgb8(255, 0, 0)));
        assert_eq!(parse_hex("#00000000").map(|c| c.a), Some(0.0));
        assert_eq!(parse_hex("FF0000"), None);
    }
}
