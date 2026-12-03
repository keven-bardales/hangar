//! Reopens the window after it crashes. A plain launch of `hangar-next` runs the window as a
//! child of itself and waits: a child that crashed is started again, one that closed normally
//! (or was stopped on purpose) ends the launch. Three crashes within a minute stop the
//! reopening, and the next start says so. Lives in the program itself so the Start menu,
//! the Linux launcher and a terminal get it alike, with no launcher script or daemon change.

use std::collections::VecDeque;
use std::process::{Command, ExitCode, ExitStatus};
use std::time::Duration;

use crate::crash_guard::Guard;

/// Set by the supervisor on the window it starts, which then runs the window itself.
/// Setting it by hand runs the window with no supervisor. `restarted` tells the window it
/// was reopened after a crash.
pub const CHILD_ENV: &str = "HANGAR_NEXT_SUPERVISED";

/// How many crashes within [`CRASH_WINDOW_MS`] stop the reopening.
const CRASHES_TO_GIVE_UP: usize = 3;
const CRASH_WINDOW_MS: u64 = 60_000;

/// The wait before reopening: lets the GPU and the window's handles go, and lets an installer
/// stopping every `hangar-next` stop this one before it starts another.
const REOPEN_DELAY: Duration = Duration::from_secs(1);

/// What the supervisor does after its window crashed.
#[derive(Debug, PartialEq, Eq)]
pub enum After {
    Reopen,
    GiveUp,
}

/// The crashes of the last minute.
#[derive(Debug, Default)]
pub struct Crashes {
    times: VecDeque<u64>,
}

impl Crashes {
    pub fn record(&mut self, now_ms: u64) -> After {
        self.times.push_back(now_ms);
        while self.times.front().is_some_and(|t| now_ms.saturating_sub(*t) > CRASH_WINDOW_MS) {
            self.times.pop_front();
        }
        match self.times.len() >= CRASHES_TO_GIVE_UP {
            true => After::GiveUp,
            false => After::Reopen,
        }
    }
}

/// Whether the window ended by crashing: a panic (101), an abort or fault (a Windows status
/// code, a fault signal). A normal close (0), a failure it reported itself (1, such as no GPU
/// at all, which reopening cannot fix) and a stop from outside (a kill, Ctrl+C) are not.
pub fn crashed(code: Option<i32>, signal: Option<i32>) -> bool {
    /// What `TerminateProcess` from Task Manager or `Stop-Process` leaves.
    const KILLED: i32 = -1;
    match (code, signal) {
        (Some(0 | 1 | KILLED), _) => false,
        (Some(_), _) => true,
        (None, Some(signal)) => FAULTS.contains(&signal),
        (None, None) => true,
    }
}

/// SIGILL, SIGABRT, SIGBUS, SIGFPE, SIGSEGV.
const FAULTS: [i32; 5] = [4, 6, SIGBUS, 8, 11];
#[cfg(target_os = "macos")]
const SIGBUS: i32 = 10;
#[cfg(not(target_os = "macos"))]
const SIGBUS: i32 = 7;

fn signal_of(status: ExitStatus) -> Option<i32> {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        status.signal()
    }
    #[cfg(not(unix))]
    {
        let _ = status;
        None
    }
}

/// How a window run ended.
#[derive(Clone, Copy, Debug)]
pub struct Exit {
    pub code: Option<i32>,
    pub signal: Option<i32>,
}

/// Runs the window as a child until it closes without crashing. `first` are the arguments
/// for the first start; a reopened window gets `again` (the profile only), so a scripted
/// `--type` is not typed twice.
pub fn run(guard: &Guard, first: Vec<String>, again: Vec<String>) -> ExitCode {
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(e) => {
            eprintln!("hangar-next: cannot find its own program to start the window: {e}");
            return ExitCode::FAILURE;
        }
    };
    let start = |args: &[String], mark: &str| {
        let status = Command::new(&exe).args(args).env(CHILD_ENV, mark).status()?;
        Ok(Exit { code: status.code(), signal: signal_of(status) })
    };
    let code = supervise(guard, first, again, start, session_ending, || {
        std::thread::sleep(REOPEN_DELAY);
        hangar_core::ids::now_ms()
    });
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}

/// The loop of [`run`], with how a window starts, whether the desktop session is ending and
/// the pause before reopening (which returns the time) passed in, so tests can drive it.
pub fn supervise(
    guard: &Guard,
    first: Vec<String>,
    again: Vec<String>,
    mut start: impl FnMut(&[String], &str) -> std::io::Result<Exit>,
    ending: impl Fn() -> bool,
    mut pause: impl FnMut() -> u64,
) -> i32 {
    let mut crashes = Crashes::default();
    let mut args = first;
    let mut mark = "1";
    loop {
        let exit = match start(&args, mark) {
            Ok(exit) => exit,
            Err(e) => {
                eprintln!("hangar-next: the window did not start: {e}");
                return 1;
            }
        };
        // A close, a kill or a logoff is no early crash, whenever it came: the next start
        // keeps its layout.
        if !crashed(exit.code, exit.signal) || ending() {
            guard.survived();
            return exit.code.filter(|c| (0..=255).contains(c)).unwrap_or(1);
        }
        eprintln!("hangar-next: the window crashed ({exit:?}); see crash.log");
        let now = pause();
        if ending() {
            guard.survived();
            return 1;
        }
        if crashes.record(now) == After::GiveUp {
            guard.give_up(&format!(
                "Hangar se cerró {CRASHES_TO_GIVE_UP} veces en un minuto y dejó de volver a \
                 abrirse solo. El detalle está en {}.",
                guard.window().with_file_name("crash.log").display()
            ));
            return 1;
        }
        args = again.clone();
        mark = "restarted";
    }
}

/// Whether Windows is logging off or shutting down, when no window may be reopened.
#[cfg(windows)]
fn session_ending() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SHUTTINGDOWN};
    // SAFETY: takes a plain value and only reads a system setting.
    unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) != 0 }
}

/// Elsewhere the session's end reaches the window as SIGTERM or SIGHUP, which [`crashed`]
/// does not count.
#[cfg(not(windows))]
fn session_ending() -> bool {
    false
}

/// Holds the right to run this profile's window for as long as the supervisor runs, so a
/// launch during the pause before a reopen waits for that window instead of opening a second.
pub fn claim(guard: &Guard) -> Option<std::fs::File> {
    let path = guard.window().with_file_name("window.lock");
    let _ = std::fs::create_dir_all(path.parent()?);
    let file =
        std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(&path).ok()?;
    file.try_lock().ok().map(|()| file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_crashes_in_a_minute_stop_the_reopening_and_older_ones_do_not_count() {
        let mut crashes = Crashes::default();
        assert_eq!(crashes.record(0), After::Reopen);
        assert_eq!(crashes.record(10_000), After::Reopen);
        assert_eq!(crashes.record(59_000), After::GiveUp, "three within a minute");
        let mut spread = Crashes::default();
        assert_eq!(spread.record(0), After::Reopen);
        assert_eq!(spread.record(40_000), After::Reopen);
        assert_eq!(spread.record(100_000), After::Reopen, "the first is over a minute old");
        assert_eq!(spread.record(110_000), After::Reopen, "so is the second, 70 s old");
        assert_eq!(spread.record(115_000), After::GiveUp, "three within 15 s");
    }

    #[test]
    fn only_a_crash_reopens_the_window() {
        assert!(!crashed(Some(0), None), "closed normally");
        assert!(!crashed(Some(1), None), "a failure it reported, such as no GPU");
        assert!(!crashed(Some(-1), None), "stopped from Task Manager or the installer");
        assert!(crashed(Some(101), None), "a panic");
        assert!(crashed(Some(0xC000_0409_u32 as i32), None), "an abort on Windows");
        assert!(crashed(Some(0xC000_0005_u32 as i32), None), "an access violation");
        assert!(crashed(None, Some(11)), "a segmentation fault");
        assert!(crashed(None, Some(6)), "an abort on Unix");
        assert!(!crashed(None, Some(15)), "SIGTERM");
        assert!(!crashed(None, Some(9)), "SIGKILL");
        assert!(!crashed(None, Some(2)), "Ctrl+C");
        assert!(!crashed(None, Some(1)), "SIGHUP, the terminal or session closed");
    }

    fn scratch(name: &str) -> (std::path::PathBuf, Guard) {
        let dir = std::env::temp_dir()
            .join(format!("hangar-next-sup-{name}-{}", std::process::id()))
            .join("hangar-next");
        let _ = std::fs::remove_dir_all(&dir);
        (dir.clone(), Guard::new(dir))
    }

    fn exit(code: i32) -> Exit {
        Exit { code: Some(code), signal: None }
    }

    #[test]
    fn a_kill_or_a_close_keeps_the_layout_and_a_crash_reopens_with_the_profile_only() {
        let (dir, guard) = scratch("kill");
        for code in [0, 1, -1] {
            let _ = guard.begin(1);
            let got = supervise(
                &guard,
                vec!["--open".into()],
                vec![],
                |_, _| Ok(exit(code)),
                || false,
                || 0,
            );
            assert_eq!(got, if code == 0 { 0 } else { 1 });
            assert_eq!(guard.begin(2), None, "exit {code} within 30 s is no early crash");
            guard.survived();
        }
        let mut runs: Vec<(Vec<String>, String)> = Vec::new();
        let mut exits = vec![exit(0), exit(101)];
        let got = supervise(
            &guard,
            vec!["--open".into(), "1".into()],
            vec!["--profile".into(), "p".into()],
            |args, mark| {
                runs.push((args.to_vec(), mark.to_string()));
                Ok(exits.pop().unwrap())
            },
            || false,
            || 0,
        );
        assert_eq!(got, 0);
        assert_eq!(runs[0], (vec!["--open".to_string(), "1".to_string()], "1".to_string()));
        assert_eq!(
            runs[1],
            (vec!["--profile".to_string(), "p".to_string()], "restarted".to_string())
        );
        std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }

    #[test]
    fn no_window_is_reopened_while_the_session_ends_and_three_crashes_give_up() {
        let (dir, guard) = scratch("ending");
        let _ = guard.begin(1);
        let mut started = 0;
        let got = supervise(
            &guard,
            vec![],
            vec![],
            |_, _| {
                started += 1;
                Ok(exit(101))
            },
            || true,
            || 0,
        );
        assert_eq!((got, started), (101, 1), "a crash during logoff is not reopened");
        assert_eq!(guard.begin(2), None, "nor does it reset the layout");
        guard.survived();
        let mut started = 0;
        let mut clock = 0;
        let got = supervise(
            &guard,
            vec![],
            vec![],
            |_, _| {
                started += 1;
                Ok(exit(101))
            },
            || false,
            || {
                clock += 1_000;
                clock
            },
        );
        assert_eq!((got, started), (1, 3));
        assert!(guard.begin(3).unwrap().contains("3 veces en un minuto"));
        std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }

    #[test]
    fn one_supervisor_holds_a_profile_at_a_time() {
        let (dir, guard) = scratch("claim");
        let held = claim(&guard).expect("the first launch claims the window");
        assert!(claim(&guard).is_none(), "a second launch finds it held");
        drop(held);
        assert!(claim(&guard).is_some(), "and gets it once the first is gone");
        std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }
}
