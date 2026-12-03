//! The colours the editor and every patch pane read, as a GtkSourceView style scheme.
//!
//! GtkSourceView ships its schemes inside the library, so one cannot be edited in place and the
//! themes it offers colour four things: a comment, a string, a keyword and everything else.
//! Hangar writes its own scheme next to its state and adds that folder to the manager's search
//! path, which is the only way a scheme can be shipped by an application.
//!
//! This module stays free of GTK so the XML it produces is unit tested.

use crate::config::state_dir;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The id inside the XML, which is what `StyleSchemeManager::scheme` is asked for.
pub const SCHEME_ID: &str = "hangar-dark";

/// Writes the scheme into `dir` and returns the file it wrote.
///
/// Only the attributes the scheme parser accepts are used: `foreground`, `background`, `bold`,
/// `italic`, `underline`, `strikethrough` and `scale`. A line of a patch is filled by a text tag
/// in `editor::fill_patch` instead, because a style's background paints behind the characters
/// and stops where the line's text does, which is not how a diff is read.
pub fn write_scheme(dir: &Path) -> io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let file = dir.join(format!("{SCHEME_ID}.xml"));
    // Rewritten on every start so a Hangar that changed its colours ships them without the user
    // deleting anything, and so a half-written file from a previous run cannot survive.
    fs::write(&file, SCHEME)?;
    Ok(file)
}

/// Where the scheme lives: the folder handed to `StyleSchemeManager::append_search_path`.
pub fn styles_dir() -> PathBuf {
    state_dir().join("styles")
}

/// Writes the scheme where GtkSourceView will be told to look. Reports the folder, or `None`
/// when it could not be written, which leaves the editor on the theme it shipped with.
pub fn install() -> Option<PathBuf> {
    let dir = styles_dir();
    match write_scheme(&dir) {
        Ok(_) => Some(dir),
        Err(e) => {
            eprintln!("hangar: could not write the colour scheme: {e}");
            None
        }
    }
}

/// The name of the language a file is read with when GtkSourceView does not recognise it.
///
/// It only answers for files Hangar's user actually opens and the library has no rule for. A
/// `.env` is the one that matters: it is `KEY=value` with `#` comments, which is what the shell
/// definition already colours.
pub fn language_fallback(file_name: &str) -> Option<&'static str> {
    let name = file_name.to_ascii_lowercase();
    let is_env = name == ".env" || name.starts_with(".env.") || name == ".envrc";
    if is_env || name.ends_with(".env") {
        return Some("sh");
    }
    match name.rsplit_once('.').map(|(_, ext)| ext) {
        Some("mjs" | "cjs") => Some("js"),
        Some("mts" | "cts") => Some("typescript"),
        Some("zsh" | "bashrc" | "profile") => Some("sh"),
        Some("lock") if name.starts_with("cargo") => Some("toml"),
        _ => None,
    }
}

const SCHEME: &str = r##"<?xml version="1.0" encoding="UTF-8"?>
<style-scheme id="hangar-dark" name="Hangar Dark" version="1.0">
  <author>Hangar</author>
  <description>Hangar's palette, for code that has to be read beside a terminal.</description>
  <metadata>
    <property name="variant">dark</property>
  </metadata>

  <color name="bg"        value="#141518"/>
  <color name="bg_soft"   value="#1b1c21"/>
  <color name="line"      value="#2a2b33"/>
  <color name="text"      value="#e6e6ea"/>
  <color name="text_soft" value="#b9bac4"/>
  <color name="faint"     value="#6b7180"/>
  <color name="blue"      value="#82aaf0"/>
  <color name="green"     value="#8cd09a"/>
  <color name="amber"     value="#e5c07b"/>
  <color name="red"       value="#f28b82"/>
  <color name="magenta"   value="#d39be8"/>
  <color name="orange"    value="#f0a67a"/>
  <color name="cyan"      value="#7fd3d0"/>

  <!-- the view itself -->
  <style name="text"                        foreground="text" background="bg"/>
  <style name="selection"                   foreground="text" background="#2e3140"/>
  <style name="selection-unfocused"         background="#262730"/>
  <style name="current-line"                background="bg_soft"/>
  <style name="current-line-number"         foreground="text_soft" background="bg_soft" bold="true"/>
  <style name="line-numbers"                foreground="#565a68" background="bg"/>
  <style name="right-margin"                foreground="line" background="line"/>
  <style name="draw-spaces"                 foreground="#3a3c45"/>
  <style name="background-pattern"          background="#17181c"/>
  <style name="bracket-match"               foreground="amber" background="#3a3426" bold="true"/>
  <style name="bracket-mismatch"            foreground="red" background="#3a2224" bold="true"/>
  <style name="search-match"                foreground="bg" background="amber"/>

  <!-- what every language maps onto -->
  <style name="def:comment"                 foreground="faint" italic="true"/>
  <style name="def:shebang"                 foreground="faint" italic="true" bold="true"/>
  <style name="def:doc-comment"             foreground="#7f87a0" italic="true"/>
  <style name="def:doc-comment-element"     foreground="cyan" italic="true"/>
  <style name="def:constant"                foreground="orange"/>
  <style name="def:string"                  foreground="green"/>
  <style name="def:special-char"            foreground="cyan"/>
  <style name="def:special-constant"        foreground="orange" bold="true"/>
  <style name="def:number"                  foreground="orange"/>
  <style name="def:floating-point"          foreground="orange"/>
  <style name="def:decimal"                 foreground="orange"/>
  <style name="def:base-n-integer"          foreground="orange"/>
  <style name="def:complex"                 foreground="orange"/>
  <style name="def:character"               foreground="green"/>
  <style name="def:boolean"                 foreground="magenta"/>
  <style name="def:identifier"              foreground="text"/>
  <style name="def:function"                foreground="blue"/>
  <style name="def:builtin"                 foreground="cyan"/>
  <style name="def:statement"               foreground="magenta" bold="true"/>
  <style name="def:keyword"                 foreground="magenta" bold="true"/>
  <style name="def:operator"                foreground="text_soft"/>
  <style name="def:type"                    foreground="amber"/>
  <style name="def:preprocessor"            foreground="#c5a3e8"/>
  <style name="def:reserved"                foreground="magenta"/>
  <style name="def:error"                   foreground="red" underline="single"/>
  <style name="def:warning"                 foreground="amber" underline="single"/>
  <style name="def:note"                    foreground="amber" bold="true"/>
  <style name="def:underlined"              italic="true" underline="single"/>
  <style name="def:heading"                 foreground="blue" bold="true"/>
  <style name="def:link-destination"        foreground="cyan" underline="single"/>
  <style name="def:deletion"                foreground="red"/>
  <style name="def:insertion"               foreground="green"/>

  <!-- the languages that get read here most -->
  <style name="js:function"                 foreground="blue"/>
  <style name="js:object"                   foreground="amber"/>
  <style name="js:properties"               foreground="cyan"/>
  <style name="js:built-in-constructor"     foreground="amber"/>
  <style name="js:built-in-function"        foreground="cyan"/>
  <style name="js:built-in-object"          foreground="amber"/>
  <style name="js:built-in-property"        foreground="cyan"/>
  <style name="js:template-literal"         foreground="green"/>
  <style name="typescript:built-in-types"   foreground="amber"/>
  <style name="typescript-type-generics:type-parameter" foreground="amber"/>
  <style name="rust:scope"                  foreground="cyan"/>
  <style name="rust:macro"                  foreground="#c5a3e8"/>
  <style name="rust:lifetime"               foreground="red" italic="true"/>
  <style name="rust:attribute"              foreground="#c5a3e8"/>
  <style name="python:builtin-function"     foreground="cyan"/>
  <style name="python:builtin-constant"     foreground="orange"/>
  <style name="python:decorator"            foreground="#c5a3e8"/>
  <style name="sh:function"                 foreground="blue"/>
  <style name="sh:variable"                 foreground="amber"/>
  <style name="sh:variable-definition"      foreground="amber"/>
  <style name="json:keyname"                foreground="blue"/>
  <style name="yaml:key"                    foreground="blue"/>
  <style name="toml:key"                    foreground="blue"/>
  <style name="xml:element-name"            foreground="blue"/>
  <style name="xml:attribute-name"          foreground="amber"/>
  <style name="css:selector-id"             foreground="amber"/>
  <style name="css:selector-class"          foreground="amber"/>
  <style name="css:known-property-value"    foreground="orange"/>
  <style name="markdown:header"             foreground="blue" bold="true"/>
  <style name="markdown:code"               foreground="green"/>
  <style name="markdown:link-text"          foreground="cyan"/>

  <!-- a patch: the foreground only, since the line's fill is a text tag -->
  <style name="diff:added-line"             foreground="#a7e0b5"/>
  <style name="diff:removed-line"           foreground="#f0a6a0"/>
  <style name="diff:changed-line"           foreground="amber"/>
  <style name="diff:diff-file"              foreground="text" bold="true"/>
  <style name="diff:location"               foreground="blue"/>
  <style name="diff:special-case"           foreground="magenta" bold="true"/>
  <style name="diff:ignore"                 foreground="faint"/>
</style-scheme>
"##;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scheme_carries_the_id_the_editor_asks_for() {
        let xml = SCHEME;
        assert!(xml.contains(&format!("id=\"{SCHEME_ID}\"")));
        assert!(xml.trim_start().starts_with("<?xml"));
        assert!(xml.trim_end().ends_with("</style-scheme>"));
    }

    #[test]
    fn it_colours_a_patch_and_the_six_languages_the_index_reads() {
        let xml = SCHEME;
        for style in [
            "diff:added-line",
            "diff:removed-line",
            "diff:location",
            "def:keyword",
            "def:string",
            "def:type",
            "def:function",
            "def:comment",
            "rust:macro",
            "js:function",
            "python:decorator",
            "sh:variable",
        ] {
            assert!(xml.contains(&format!("name=\"{style}\"")), "{style} has no colour");
        }
    }

    #[test]
    fn every_colour_a_style_names_is_declared() {
        let xml = SCHEME;
        let declared: Vec<&str> = xml
            .lines()
            .filter_map(|line| line.trim().strip_prefix("<color name=\""))
            .filter_map(|rest| rest.split('"').next())
            .collect();
        for line in xml.lines().filter(|l| l.trim().starts_with("<style ")) {
            for attribute in ["foreground=\"", "background=\""] {
                let Some(rest) = line.split_once(attribute) else { continue };
                let value = rest.1.split('"').next().unwrap_or_default();
                let known = value.starts_with('#') || declared.contains(&value);
                assert!(known, "{value} is used but never declared");
            }
        }
    }

    #[test]
    fn writing_the_scheme_twice_leaves_one_file_with_the_same_bytes() {
        let dir = std::env::temp_dir().join(format!("hangar-theme-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let first = write_scheme(&dir).expect("the scheme could not be written");
        let before = fs::read_to_string(&first).unwrap();
        let second = write_scheme(&dir).expect("the scheme could not be written again");
        assert_eq!(first, second);
        assert_eq!(before, fs::read_to_string(&second).unwrap());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_env_file_is_read_as_a_shell_script() {
        for name in [".env", ".env.local", ".env.production", "app.env", ".envrc"] {
            assert_eq!(language_fallback(name), Some("sh"), "{name} would open as plain text");
        }
        assert_eq!(language_fallback("main.rs"), None, "the library already knows this one");
        assert_eq!(language_fallback("notes.md"), None);
    }
}
