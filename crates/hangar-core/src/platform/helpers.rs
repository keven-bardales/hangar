//! The small Linux programs Hangar runs for clipboard pictures, the file picker, desktop
//! notifications and the lid switch. None of them is required to start, so a missing one is
//! said once, in Spanish, with the package that brings it.

use std::sync::Mutex;

/// A program Hangar runs and the package that installs it on Debian/Ubuntu and on Fedora.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Helper {
    pub program: &'static str,
    pub apt: &'static str,
    pub dnf: &'static str,
    /// What does not work without it, after "para".
    pub for_what: &'static str,
}

pub const HELPERS: &[Helper] = &[
    Helper {
        program: "wl-paste",
        apt: "wl-clipboard",
        dnf: "wl-clipboard",
        for_what: "pegar imágenes y archivos en Wayland",
    },
    Helper {
        program: "xclip",
        apt: "xclip",
        dnf: "xclip",
        for_what: "pegar imágenes y archivos en X11",
    },
    Helper {
        program: "zenity",
        apt: "zenity",
        dnf: "zenity",
        for_what: "elegir un archivo para mandar",
    },
    Helper {
        program: "kdialog",
        apt: "kdialog",
        dnf: "kdialog",
        for_what: "elegir un archivo para mandar",
    },
    Helper {
        program: "notify-send",
        apt: "libnotify-bin",
        dnf: "libnotify",
        for_what: "mostrar las notificaciones del escritorio",
    },
    Helper {
        program: "gdbus",
        apt: "libglib2.0-bin",
        dnf: "glib2",
        for_what: "quitar una notificación al abrir su sesión",
    },
    Helper {
        program: "systemd-inhibit",
        apt: "systemd",
        dnf: "systemd",
        for_what: "seguir trabajando con la tapa cerrada",
    },
    Helper {
        program: "xdg-open",
        apt: "xdg-utils",
        dnf: "xdg-utils",
        for_what: "abrir carpetas y enlaces",
    },
];

pub fn helper(program: &str) -> Option<Helper> {
    HELPERS.iter().copied().find(|h| h.program == program)
}

/// What the window says when `program` is not installed.
pub fn missing_message(program: &str) -> String {
    match helper(program) {
        Some(h) if h.apt == h.dnf => format!(
            "Falta {} para {}: instalá el paquete {} (apt o dnf).",
            h.program, h.for_what, h.apt
        ),
        Some(h) => format!(
            "Falta {} para {}: instalá el paquete {} (apt) o {} (dnf).",
            h.program, h.for_what, h.apt, h.dnf
        ),
        None => format!("Falta el programa {program}: instalalo y probá de nuevo."),
    }
}

/// Whether starting a program failed because it is not installed.
pub fn is_missing(error: &std::io::Error) -> bool {
    error.kind() == std::io::ErrorKind::NotFound
}

/// The programs already reported, and the messages the window has not shown yet.
#[derive(Debug, Default)]
pub struct Reports {
    said: Vec<&'static str>,
    pending: Vec<String>,
}

impl Reports {
    /// Queues the message for `program` the first time only; says whether it queued it.
    pub fn missing(&mut self, program: &'static str) -> bool {
        if self.said.contains(&program) {
            return false;
        }
        self.said.push(program);
        self.pending.push(missing_message(program));
        true
    }

    /// The next message to show, oldest first.
    pub fn take(&mut self) -> Option<String> {
        (!self.pending.is_empty()).then(|| self.pending.remove(0))
    }
}

static REPORTS: Mutex<Reports> = Mutex::new(Reports { said: Vec::new(), pending: Vec::new() });

/// Says once per run that `program` is missing; the window picks it up with [`take_notice`].
/// It also goes to the log.
pub fn report_missing(program: &'static str) {
    let mut reports = REPORTS.lock().unwrap_or_else(|e| e.into_inner());
    if reports.missing(program) {
        eprintln!("hangar: {}", missing_message(program));
    }
}

/// A missing-program message the window has not shown yet.
pub fn take_notice() -> Option<String> {
    REPORTS.lock().unwrap_or_else(|e| e.into_inner()).take()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_helper_names_its_package_once() {
        let mut reports = Reports::default();
        assert!(reports.missing("notify-send"));
        assert!(!reports.missing("notify-send"), "the second time says nothing");
        assert!(reports.missing("wl-paste"));
        assert_eq!(
            reports.take().as_deref(),
            Some(
                "Falta notify-send para mostrar las notificaciones del escritorio: instalá el \
                 paquete libnotify-bin (apt) o libnotify (dnf)."
            )
        );
        assert_eq!(
            reports.take().as_deref(),
            Some(
                "Falta wl-paste para pegar imágenes y archivos en Wayland: instalá el paquete \
                 wl-clipboard (apt o dnf)."
            )
        );
        assert_eq!(reports.take(), None);
    }

    #[test]
    fn every_helper_has_both_package_names() {
        for h in HELPERS {
            assert!(!h.apt.is_empty() && !h.dnf.is_empty(), "{}", h.program);
            assert!(missing_message(h.program).contains(h.apt));
        }
        assert!(missing_message("raro").contains("raro"));
        assert!(is_missing(&std::io::Error::from(std::io::ErrorKind::NotFound)));
        assert!(!is_missing(&std::io::Error::from(std::io::ErrorKind::PermissionDenied)));
    }
}
