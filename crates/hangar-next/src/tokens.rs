//! The brand tokens from `brand/tokens.toml`, read once at start. `DESIGN.md` explains what each
//! value is for; this module only turns the file into typed values. A token the window does not
//! draw yet is left out here and ignored when the file is read, so it is added with its first use.

use serde::Deserialize;
use std::collections::BTreeMap;

/// The tokens file, built into the binary so the client looks the same wherever it runs.
pub const TOKENS_TOML: &str = include_str!("../brand/tokens.toml");

/// A straight-alpha sRGB color, each channel 0..=255.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    /// Reads `#RRGGBB` or `#RRGGBBAA`.
    pub fn parse(text: &str) -> Result<Rgba, String> {
        let hex =
            text.strip_prefix('#').ok_or_else(|| format!("{text:?} does not start with #"))?;
        if !hex.is_ascii() || !(hex.len() == 6 || hex.len() == 8) {
            return Err(format!("{text:?} is not #RRGGBB or #RRGGBBAA"));
        }
        let byte = |i: usize| {
            u8::from_str_radix(&hex[i..i + 2], 16).map_err(|_| format!("{text:?} is not hex"))
        };
        let a = if hex.len() == 8 { byte(6)? } else { 255 };
        Ok(Rgba { r: byte(0)?, g: byte(2)?, b: byte(4)?, a })
    }

    #[cfg(test)]
    pub fn rgb(rgb: u32) -> Rgba {
        Rgba { r: (rgb >> 16) as u8, g: (rgb >> 8) as u8, b: rgb as u8, a: 255 }
    }
}

impl<'de> Deserialize<'de> for Rgba {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Rgba::parse(&text).map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct Tokens {
    pub schema: u32,
    pub default_theme: String,
    #[serde(rename = "type")]
    pub type_scale: BTreeMap<String, TypeStyle>,
    pub size: BTreeMap<String, f32>,
    pub theme: Themes,
}

#[derive(Clone, Copy, Debug, Deserialize)]
pub struct TypeStyle {
    pub size: f32,
    pub line_height: f32,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Themes {
    pub dark: Theme,
    pub light: Theme,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Theme {
    pub bg: Bg,
    pub border: Border,
    pub text: Text,
    pub accent: Accent,
    pub status: Status,
    pub state: StateColors,
    pub pr: PrColors,
    pub terminal: TerminalColors,
}

#[derive(Clone, Copy, Debug, Deserialize)]
pub struct Bg {
    pub base: Rgba,
    pub panel: Rgba,
    pub elevated: Rgba,
    pub hover: Rgba,
    pub selected: Rgba,
    pub attention: Rgba,
    pub scrim: Rgba,
}

#[derive(Clone, Copy, Debug, Deserialize)]
pub struct Border {
    pub subtle: Rgba,
    pub default: Rgba,
    pub strong: Rgba,
}

#[derive(Clone, Copy, Debug, Deserialize)]
pub struct Text {
    pub primary: Rgba,
    pub secondary: Rgba,
    pub tertiary: Rgba,
    pub disabled: Rgba,
}

#[derive(Clone, Copy, Debug, Deserialize)]
pub struct Accent {
    pub default: Rgba,
    pub hover: Rgba,
    pub pressed: Rgba,
    /// Text on an accent fill.
    pub on: Rgba,
    /// The accent at low opacity: the fill of an active toggle or toolbar item.
    pub soft: Rgba,
}

#[derive(Clone, Copy, Debug, Deserialize)]
pub struct Status {
    pub danger: Rgba,
}

#[derive(Clone, Copy, Debug, Deserialize)]
pub struct StateColors {
    pub working: Rgba,
    pub needs: Rgba,
    pub done: Rgba,
    pub paused: Rgba,
}

#[derive(Clone, Copy, Debug, Deserialize)]
pub struct PrColors {
    pub open: Rgba,
    pub draft: Rgba,
    pub merged: Rgba,
    pub closed: Rgba,
}

#[derive(Clone, Copy, Debug, Deserialize)]
pub struct TerminalColors {
    pub background: Rgba,
    pub foreground: Rgba,
    pub cursor: Rgba,
    pub selection: Rgba,
    pub ansi: [Rgba; 16],
}

impl Tokens {
    pub fn parse(text: &str) -> Result<Tokens, String> {
        let tokens: Tokens = toml::from_str(text).map_err(|e| e.to_string())?;
        if tokens.schema != 1 {
            return Err(format!("tokens schema {} is not 1", tokens.schema));
        }
        Ok(tokens)
    }

    /// The tokens built into the binary.
    pub fn bundled() -> Result<Tokens, String> {
        Tokens::parse(TOKENS_TOML)
    }

    pub fn theme(&self, name: &str) -> &Theme {
        match name {
            "light" => &self.theme.light,
            _ => &self.theme.dark,
        }
    }

    pub fn size(&self, name: &str, default: f32) -> f32 {
        self.size.get(name).copied().unwrap_or(default)
    }

    pub fn type_style(&self, name: &str) -> TypeStyle {
        let fallback = TypeStyle { size: 13.0, line_height: 18.0 };
        self.type_scale.get(name).copied().unwrap_or(fallback)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bundled_tokens_load_with_the_values_design_md_names() {
        let tokens = Tokens::bundled().unwrap();
        assert_eq!(tokens.default_theme, "dark");
        let dark = tokens.theme("dark");
        assert_eq!(dark.bg.base, Rgba::rgb(0x121212));
        assert_eq!(dark.state.needs, Rgba::rgb(0xF2B84B));
        assert_eq!(dark.terminal.ansi[4], Rgba::rgb(0x60A5FA));
        assert_eq!(dark.accent.default, Rgba::rgb(0x3B82F6));
        assert_eq!(dark.bg.scrim, Rgba { r: 0, g: 0, b: 0, a: 0x80 });
        assert_eq!(tokens.size("activitybar", 0.0), 44.0);
        assert_eq!(tokens.size("sidebar", 0.0), 370.0);
        assert_eq!(tokens.type_style("mono").line_height, 18.0);
        assert_eq!(tokens.theme("light").bg.base, Rgba::rgb(0xFBFBFD));
    }

    #[test]
    fn colors_parse_with_and_without_alpha_and_refuse_the_rest() {
        assert_eq!(Rgba::parse("#7C9CFF24").unwrap(), Rgba { r: 0x7C, g: 0x9C, b: 0xFF, a: 0x24 });
        assert_eq!(Rgba::parse("#ffffff").unwrap(), Rgba::rgb(0xFFFFFF));
        for bad in ["7C9CFF", "#7C9", "#GGGGGG", "#7C9CFF2", "#ñ7C9CF"] {
            assert!(Rgba::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_dark_surfaces_are_neutral_black_not_tinted() {
        let dark = Tokens::bundled().unwrap().theme("dark").clone();
        let b = dark.bg;
        for (name, c) in [
            ("base", b.base),
            ("panel", b.panel),
            ("elevated", b.elevated),
            ("hover", b.hover),
            ("selected", b.selected),
            ("terminal", dark.terminal.background),
        ] {
            assert!(c.r == c.g && c.g == c.b, "bg.{name} {c:?} is a grey");
            assert!(c.r <= 0x30, "bg.{name} {c:?} is near black");
        }
        assert!(b.base.r < b.panel.r && b.panel.r < b.elevated.r, "each step is lighter");
        assert_eq!(dark.terminal.background, b.base, "the terminal sits on the window's black");
    }

    #[test]
    fn the_main_text_pairs_meet_wcag_contrast_in_both_themes() {
        let tokens = Tokens::bundled().unwrap();
        for name in ["dark", "light"] {
            let t = tokens.theme(name);
            let b = t.bg;
            let surfaces = [
                ("base", b.base),
                ("panel", b.panel),
                ("elevated", b.elevated),
                ("hover", b.hover),
            ];
            let check = |fg: Rgba, fg_name: &str, bg: Rgba, bg_name: &str, min: f64| {
                let ratio = contrast(fg, bg);
                assert!(ratio >= min, "{name}: {fg_name} on {bg_name} is {ratio:.2}, under {min}");
            };
            for (bg_name, bg) in surfaces.iter().copied().chain([("selected", b.selected)]) {
                check(t.text.primary, "text.primary", bg, bg_name, 7.0);
                check(t.text.secondary, "text.secondary", bg, bg_name, 4.5);
                check(t.text.tertiary, "text.tertiary", bg, bg_name, 4.5);
            }
            for (bg_name, bg) in [("base", b.base), ("panel", b.panel), ("elevated", b.elevated)] {
                check(t.accent.default, "accent (links)", bg, bg_name, 4.5);
                for (state, c) in [
                    ("working", t.state.working),
                    ("needs", t.state.needs),
                    ("done", t.state.done),
                    ("paused", t.state.paused),
                    ("danger", t.status.danger),
                ] {
                    check(c, state, bg, bg_name, 4.5);
                }
            }
            check(b.base, "bg.base (button label)", t.accent.default, "accent fill", 4.5);
            check(t.terminal.foreground, "terminal fg", t.terminal.background, "terminal bg", 7.0);
        }
    }

    /// The WCAG 2 contrast ratio of two opaque colors.
    fn contrast(a: Rgba, b: Rgba) -> f64 {
        fn luminance(c: Rgba) -> f64 {
            let lin = |v: u8| {
                let v = f64::from(v) / 255.0;
                if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
        }
        let (la, lb) = (luminance(a), luminance(b));
        (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
    }

    #[test]
    fn a_file_of_another_schema_is_refused() {
        let other = TOKENS_TOML.replacen("schema = 1", "schema = 2", 1);
        assert!(Tokens::parse(&other).unwrap_err().contains("schema 2"));
    }
}
