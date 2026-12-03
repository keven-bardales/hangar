//! One window per profile. A second `hangar-next` started while one is open for the same
//! profile asks it, through hangard, to come to the front and run the options it was given
//! (`--open`, `--type`, `--view`, `--leader`), then exits. Each profile has its own hangard
//! and state folder, so windows of different profiles never see each other.

use hangar_core::control::{self, Snapshot};

/// How long the second launch waits for the open window's answer, beyond the reply grace.
const WAIT_SECS: u64 = 2;

/// Whether a window already open for this profile took over this launch; `args` are the
/// arguments it was started with, `--profile` left out.
pub fn hand_over(args: &[String]) -> bool {
    if !hands_over(args) {
        return false;
    }
    let snapshot = std::fs::read_to_string(control::snapshot_path()).ok();
    if !daemon_alive(snapshot.as_deref(), hangar_core::ids::now_ms()) {
        return false;
    }
    let_the_window_come_forward();
    match control::cli::raise_window(args.to_vec(), WAIT_SECS) {
        Ok(reply) if reply.ok => {
            println!("hangar-next: ya había una ventana abierta; la traje al frente");
            true
        }
        _ => false,
    }
}

/// A run that photographs its own window and closes it (`--screenshot`) always gets one.
fn hands_over(args: &[String]) -> bool {
    !args.iter().any(|a| a == "--screenshot")
}

/// Whether hangard answers requests for this profile: its `sessions.json` heartbeat is fresh.
/// With no daemon there is no window to raise, and waiting for an answer would only delay the
/// start.
fn daemon_alive(snapshot: Option<&str>, now_ms: u64) -> bool {
    let Some(snapshot) = snapshot.and_then(|t| serde_json::from_str::<Snapshot>(t).ok()) else {
        return false;
    };
    now_ms.saturating_sub(snapshot.written_ms) <= control::STALE_MS
}

/// Windows lets only the program the user is working with bring a window to the front; this
/// launch is that program, so it passes the right on to the window that will raise itself.
#[cfg(windows)]
pub fn let_the_window_come_forward() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
    // SAFETY: takes a plain value and only changes who may set the foreground window.
    unsafe {
        AllowSetForegroundWindow(ASFW_ANY);
    }
}

/// X11 and Wayland take the window's own activation request.
#[cfg(not(windows))]
pub fn let_the_window_come_forward() {}

/// The arguments a second launch passes on: all but `--profile <dir>`, which chose where it
/// looked and means nothing to the window already open for that profile.
pub fn forwarded(args: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--profile" => {
                args.next();
            }
            _ => out.push(arg.clone()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(text: &str) -> Vec<String> {
        text.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn a_screenshot_run_keeps_its_own_window_and_the_rest_hand_over() {
        assert!(hands_over(&[]));
        assert!(hands_over(&strings("--open 2 --view chat")));
        assert!(!hands_over(&strings("--screenshot shot.png 3")));
    }

    #[test]
    fn only_a_fresh_heartbeat_means_a_daemon_answers() {
        let now = 1_000_000;
        let at = |ms: u64| format!(r#"{{"written_ms":{ms},"active":null,"sessions":[]}}"#);
        assert!(daemon_alive(Some(&at(now - 1_000)), now));
        assert!(!daemon_alive(Some(&at(now - control::STALE_MS - 1)), now), "a stale one");
        assert!(!daemon_alive(None, now), "no file");
        assert!(!daemon_alive(Some("{half"), now), "unreadable");
    }

    #[test]
    fn the_profile_stays_behind_and_everything_else_is_passed_on() {
        let args = strings("--profile C:/p --open 2 --type hola");
        assert_eq!(forwarded(&args), strings("--open 2 --type hola"));
        assert_eq!(forwarded(&strings("--profile")), Vec::<String>::new());
    }
}
