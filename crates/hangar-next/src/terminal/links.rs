//! What text in a terminal is a link and where it leads. The parser is
//! `hangar_core::links`, shared with chat mode; this keeps the words the tooltip says.

pub use hangar_core::links::{Target, find, osc8, resolve};

/// The words the tooltip says about a link.
pub fn describe(target: &Target) -> String {
    match target {
        Target::Web(url) => format!("Ctrl+clic abre {url}"),
        Target::File { path, line, col } => {
            let name = path.display();
            match (line, col) {
                (Some(l), Some(c)) => format!("Ctrl+clic abre {name}, línea {l}, columna {c}"),
                (Some(l), None) => format!("Ctrl+clic abre {name}, línea {l}"),
                _ => format!("Ctrl+clic abre {name}"),
            }
        }
        Target::Refused(uri) => format!("Hangar no abre este enlace: {uri}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tooltip_names_the_target() {
        assert_eq!(
            describe(&Target::Web("https://github.com/o/r/pull/7".into())),
            "Ctrl+clic abre https://github.com/o/r/pull/7"
        );
        let at = Target::File { path: "src/app.rs".into(), line: Some(42), col: None };
        assert_eq!(describe(&at), "Ctrl+clic abre src/app.rs, línea 42");
        assert!(describe(&Target::Refused("javascript:x".into())).starts_with("Hangar no abre"));
    }
}
