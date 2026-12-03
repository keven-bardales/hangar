//! Linux desktop notifications through `notify-send`, with a click that brings the window to
//! the session, as the GTK window's GIO notifications with their "app.select-session" action.
//! `--wait` keeps `notify-send` running until the notification is clicked or closed, and it
//! prints the action's name on a click, so each notification waits on its own thread.
//! `--print-id` prints the notification's number first, which [`withdraw`] uses to take it off
//! the desktop when the session is opened, as Windows withdraws its toast.

#[cfg(not(windows))]
use std::collections::HashMap;
#[cfg(not(windows))]
use std::process::Child;
#[cfg(not(windows))]
use std::sync::mpsc::{Receiver, Sender, channel};
#[cfg(not(windows))]
use std::sync::{Mutex, OnceLock};

/// The action `notify-send` prints when the notification itself is clicked.
const OPEN: &str = "open";

#[cfg(not(windows))]
static CLICKED: OnceLock<Mutex<Option<Sender<String>>>> = OnceLock::new();

/// The notification on the desktop for each session: its number once `notify-send` printed
/// it, and the waiting `notify-send` itself.
#[cfg(not(windows))]
struct Shown {
    serial: u64,
    id: Option<u32>,
    child: Child,
}

#[cfg(not(windows))]
static SHOWN: OnceLock<Mutex<HashMap<String, Shown>>> = OnceLock::new();

#[cfg(not(windows))]
fn shown() -> std::sync::MutexGuard<'static, HashMap<String, Shown>> {
    SHOWN.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// The sessions whose notification was clicked; a later call replaces the earlier receiver.
#[cfg(not(windows))]
pub fn clicks() -> Receiver<String> {
    let (sender, receiver) = channel();
    *CLICKED.get_or_init(|| Mutex::new(None)).lock().unwrap_or_else(|e| e.into_inner()) =
        Some(sender);
    receiver
}

/// The arguments of `notify-send` for one notification: the app, a default action that opens
/// the session, `--wait` so the click is heard, `--print-id` so it can be withdrawn, then the
/// title and the body.
pub fn args(title: &str, body: &str) -> Vec<String> {
    let clean = |text: &str| text.chars().filter(|c| !c.is_control()).collect::<String>();
    vec![
        "--app-name=Hangar".into(),
        format!("--action={OPEN}=Abrir"),
        "--wait".into(),
        "--print-id".into(),
        // A title that starts with "-" would be read as an option.
        "--".into(),
        clean(title),
        // The body is markup to most notification servers: a session's text must not add
        // links or images to it.
        escape_markup(&clean(body)),
    ]
}

fn escape_markup(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// The notification's number, from the first line `notify-send --print-id` prints.
pub fn printed_id(line: &str) -> Option<u32> {
    line.trim().parse().ok()
}

/// Whether what `notify-send --wait` printed says the notification was clicked.
pub fn was_clicked(printed: &str) -> bool {
    printed.lines().any(|line| line.trim() == OPEN)
}

/// The `gdbus` arguments that take notification `id` off the desktop.
pub fn close_args(id: u32) -> Vec<String> {
    [
        "call",
        "--session",
        "--dest",
        "org.freedesktop.Notifications",
        "--object-path",
        "/org/freedesktop/Notifications",
        "--method",
        "org.freedesktop.Notifications.CloseNotification",
    ]
    .into_iter()
    .map(String::from)
    .chain([id.to_string()])
    .collect()
}

/// Shows a notification for `pane`; a click on it sends `pane` to [`clicks`]. An earlier one
/// for the same session is withdrawn, so a session has one on the desktop.
#[cfg(not(windows))]
pub fn show(pane: &str, title: &str, body: &str) -> std::io::Result<()> {
    use std::io::{BufRead, BufReader, Read};
    use std::sync::atomic::{AtomicU64, Ordering};
    static SERIAL: AtomicU64 = AtomicU64::new(0);

    withdraw(pane);
    let spawned = hangar_core::platform::command("notify-send")
        .args(args(title, body))
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn();
    let mut child = match spawned {
        Ok(child) => child,
        Err(e) => {
            if hangar_core::platform::helpers::is_missing(&e) {
                hangar_core::platform::helpers::report_missing("notify-send");
            }
            return Err(e);
        }
    };
    let Some(stdout) = child.stdout.take() else { return Ok(()) };
    let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
    shown().insert(pane.to_string(), Shown { serial, id: None, child });
    let pane = pane.to_string();
    let plain: Vec<String> = args(title, body).into_iter().skip(4).collect();
    std::thread::Builder::new().name("hangar-next notification".into()).spawn(move || {
        let mut reader = BufReader::new(stdout);
        let mut first = String::new();
        let _ = reader.read_line(&mut first);
        let id = printed_id(&first);
        if let Some(entry) = shown().get_mut(&pane).filter(|s| s.serial == serial) {
            entry.id = id;
        }
        let mut rest = String::new();
        let _ = reader.read_to_string(&mut rest);
        // Still listed means nobody withdrew it: this thread reaps the process.
        let mine = {
            let mut map = shown();
            match map.get(&pane).is_some_and(|s| s.serial == serial) {
                true => map.remove(&pane),
                false => None,
            }
        };
        let Some(Shown { mut child, .. }) = mine else { return };
        let Ok(status) = child.wait() else { return };
        // A libnotify older than 0.7.9 knows neither --action nor --wait: shown without a click.
        if !status.success() && id.is_none() {
            let _ = hangar_core::platform::command("notify-send")
                .arg("--app-name=Hangar")
                .args(plain)
                .spawn();
            return;
        }
        if !was_clicked(&format!("{first}{rest}")) {
            return;
        }
        let sender = CLICKED.get_or_init(|| Mutex::new(None));
        if let Some(sender) = sender.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            let _ = sender.send(pane);
        }
    })?;
    Ok(())
}

/// Takes the session's notification off the desktop and ends its waiting `notify-send`. The
/// window calls it when it opens a session, so `gdbus` runs on a thread of its own.
#[cfg(not(windows))]
pub fn withdraw(pane: &str) {
    let Some(Shown { id, mut child, .. }) = shown().remove(pane) else { return };
    let closing = move || {
        if let Some(id) = id {
            match hangar_core::platform::command("gdbus").args(close_args(id)).output() {
                Err(e) if hangar_core::platform::helpers::is_missing(&e) => {
                    hangar_core::platform::helpers::report_missing("gdbus")
                }
                _ => {}
            }
        }
        let _ = child.kill();
        let _ = child.wait();
    };
    if let Err(e) = std::thread::Builder::new().name("hangar-next withdraw".into()).spawn(closing) {
        eprintln!("hangar-next: the notification was not withdrawn: {e}");
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_body_cannot_add_markup_to_the_notification() {
        let args = super::args("A & B", "<a href=\"https://x\">ver</a> & <img src=\"/y\">");
        assert_eq!(args[5], "A & B", "the title is plain text");
        assert_eq!(
            args[6],
            "&lt;a href=\"https://x\"&gt;ver&lt;/a&gt; &amp; &lt;img src=\"/y\"&gt;"
        );
    }

    #[test]
    fn a_notification_asks_to_be_waited_on_and_a_click_names_its_action() {
        let args = super::args("Te necesita: -tarea\u{7}", "hangar");
        assert_eq!(
            args,
            [
                "--app-name=Hangar",
                "--action=open=Abrir",
                "--wait",
                "--print-id",
                "--",
                "Te necesita: -tarea",
                "hangar"
            ]
        );
        assert!(super::was_clicked("41\nopen\n"));
        assert!(!super::was_clicked("41\n"), "closed without a click prints only its number");
        assert!(!super::was_clicked("opened\n"));
    }

    #[test]
    fn a_notification_is_withdrawn_by_the_number_it_printed() {
        assert_eq!(super::printed_id("41\n"), Some(41));
        assert_eq!(super::printed_id("open\n"), None);
        assert_eq!(super::printed_id(""), None);
        assert_eq!(
            super::close_args(41),
            [
                "call",
                "--session",
                "--dest",
                "org.freedesktop.Notifications",
                "--object-path",
                "/org/freedesktop/Notifications",
                "--method",
                "org.freedesktop.Notifications.CloseNotification",
                "41"
            ]
        );
    }
}
