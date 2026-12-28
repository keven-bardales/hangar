//! `hangar-next`, the GPU-drawn Hangar client. It keeps no session alive: every terminal runs in
//! `hangard`, and this window attaches to one, draws its grid and types into it.

// A release build on Windows is a window program, so no console opens beside it; see
// `console_of_the_parent` for where its output goes.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod attention;
mod badge;
mod browser;
mod cards;
mod chat;
mod context;
mod controls;
mod crash_guard;
mod dialogs;
mod gpu_errors;
mod icons;
mod ide;
mod inbox;
mod input;
mod instance;
mod keymap;
mod link;
mod local;
mod notices;
#[cfg(any(not(windows), test))]
mod notify_desktop;
mod paint;
mod quick;
mod screen;
mod script;
mod scroll;
mod single;
mod speech;
mod supervise;
mod terminal_view;
#[cfg(windows)]
mod toast;
mod tokens;
mod typography;

use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "usage: hangar-next [--profile <dir>] [--open <n>] [--open-session <id>]
                   [--type <text>] [--split]
                   [--leader] [--view <what>] [--theme dark|light]
                   [--screenshot <png> <seconds>] [--window <name>]

Connects to the hangard serving the real Hangar folders, or the one started with
`hangard --profile <dir>` when a profile is given, by --profile or by HANGAR_PROFILE.

To check a change without touching the mouse or keyboard: --open opens the n-th card
(--open-session the session with that id),
--type types into it once it answers (\\n is Enter), --split splits the main area first,
--leader opens the leader's guide, --view opens options, palette, bandeja, away, list,
menu, hover, context (the Contexto panel) or quiet (the No molestar picker) once sessions
arrive, turns No molestar on for 42 minutes through hangard with quiet-on, puts the first
session of the bandeja off with snooze, or opens the opened card in chat mode with chat,
chat:<words> (searching them), chat:agent (its first subagent), chat:picture (scrolled to its
newest picture), chat:image (that picture opened large), chat:steps (its newest tool calls
open) or chat:commands (the \"/\" list). More views: picker (Nueva sesión), worktree (Nuevo
worktree), newchat, addrepo, saveview, rename, icon, delete (Borrar el worktree… of the opened
card), close (the first card's ¿cerrar?), closetabs, tabmenu, bell, panel, lid, hide (the
sidebar), f8 (dictation held), chats (Ctrl+K on the closed chats) and mark:<state> (the first
card marked through hangard); several go in turn separated by commas, as mark:needs-you,bell.
--theme draws the window in the light or the dark theme of the brand tokens.
--screenshot saves a picture of the window after <seconds> and closes it.

One window per profile: started while one is open for the same profile, hangar-next brings
that window to the front, hands it --open, --type, --view and --leader, and exits. A run
with --screenshot always opens its own window. --window <name> opens an extra window with its
own layout, session filter and taskbar button (\"Nueva ventana\" picks the name).";

fn main() -> ExitCode {
    fast_window();
    #[cfg(all(windows, not(debug_assertions)))]
    console_of_the_parent();
    let all: Vec<String> = std::env::args().skip(1).collect();
    let mut rest = Vec::new();
    let script = match script::Script::parse(&all, &mut rest) {
        Ok(script) => script,
        Err(e) => {
            eprintln!("hangar-next: {e}\n{USAGE}");
            return ExitCode::FAILURE;
        }
    };
    let mut args = rest.into_iter();
    let mut profile: Option<PathBuf> = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--window" => match args.next() {
                Some(name) => {
                    if let Err(e) = instance::set(&name) {
                        eprintln!("hangar-next: {e}");
                        return ExitCode::FAILURE;
                    }
                }
                None => {
                    eprintln!("{USAGE}");
                    return ExitCode::FAILURE;
                }
            },
            "--profile" => match args.next() {
                Some(dir) => {
                    let dir = std::path::absolute(&dir).unwrap_or(dir.into());
                    // The client reads the profile's config and state, never the real ones.
                    if let Err(e) = hangar_core::config::use_profile(&dir) {
                        eprintln!("hangar-next: {e}");
                        return ExitCode::FAILURE;
                    }
                    profile = Some(dir);
                }
                None => {
                    eprintln!("{USAGE}");
                    return ExitCode::FAILURE;
                }
            },
            "-h" | "--help" => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            other => {
                eprintln!("hangar-next: unknown argument {other:?}\n{USAGE}");
                return ExitCode::FAILURE;
            }
        }
    }
    // `HANGAR_PROFILE`, as the other programs read it, when no --profile was given.
    if profile.is_none()
        && let Some(dir) = profile_from_env(std::env::var_os(hangar_core::config::PROFILE_ENV))
    {
        let dir = std::path::absolute(&dir).unwrap_or(dir);
        if let Err(e) = hangar_core::config::use_profile(&dir) {
            eprintln!("hangar-next: {e}");
            return ExitCode::FAILURE;
        }
        profile = Some(dir);
    }
    hangar_core::config::make_roots_private();
    // Read and dropped at once, so nothing the window starts inherits it.
    let supervised = std::env::var(supervise::CHILD_ENV).ok();
    // SAFETY: still before any thread exists.
    unsafe { std::env::remove_var(supervise::CHILD_ENV) };
    let shooting = script.screenshot.is_some();
    let guard = crash_guard::Guard::new(instance::dir(profile.as_deref()));
    instance::own_taskbar_button();
    if supervised.is_none() {
        // One window per profile: the one already open comes to the front instead. An extra
        // window asked for by name is the exception.
        if instance::is_main() && single::hand_over(&single::forwarded(&all)) {
            return ExitCode::SUCCESS;
        }
        // A photograph run ends on its own and is never reopened.
        if !shooting {
            // Another supervisor of this profile is reopening its window: wait for that one.
            let Some(_held) = claim_or_hand_over(&guard, &single::forwarded(&all)) else {
                return ExitCode::SUCCESS;
            };
            single::let_the_window_come_forward();
            let mut again = match &profile {
                Some(dir) => vec!["--profile".to_string(), dir.display().to_string()],
                None => Vec::new(),
            };
            again.extend(instance::args());
            // The windows that carry a letter open with the first one.
            if instance::is_main() {
                instance::reopen_lettered(profile.as_deref());
            }
            return supervise::run(&guard, all, again);
        }
    }
    let mut tokens = match tokens::Tokens::bundled() {
        Ok(tokens) => tokens,
        Err(e) => {
            eprintln!("hangar-next: the bundled brand tokens do not load: {e}");
            return ExitCode::FAILURE;
        }
    };
    if let Some(theme) = &script.theme {
        tokens.default_theme = theme.clone();
    }
    crash_log(profile.as_deref());
    #[cfg(any(all(windows, not(debug_assertions)), target_os = "linux"))]
    log_without_a_console(profile.as_deref());
    let mut script = script;
    if !shooting {
        let now = hangar_core::ids::now_ms() / 1000;
        let reopened = (supervised.as_deref() == Some("restarted"))
            .then(|| "Hangar se cerró de forma inesperada y se volvió a abrir.".to_string());
        let notices: Vec<String> = reopened.into_iter().chain(guard.begin(now)).collect();
        script.notice = (!notices.is_empty()).then(|| notices.join(" "));
        let lived = guard.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(crash_guard::EARLY_SECS));
            lived.survived();
        });
    }
    #[cfg(windows)]
    above_normal_priority();
    let result = app::run(tokens, profile, script);
    if !shooting {
        guard.survived();
    }
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("hangar-next: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Sets what wgpu and iced read from the environment so the window draws as fast as the
/// machine allows. Each variable still wins when the user sets it, and `docs/performance.md`
/// says why each default is what it is.
///
/// The adapter is left to iced, which asks for the high-performance one: the discrete GPU of a
/// laptop that has two. On Windows the window draws with Direct3D 12, the backend its drivers
/// are built for, and presents in `mailbox` mode: the screen shows the newest finished frame
/// and a frame that is late is replaced instead of waiting a whole refresh behind the queue.
fn fast_window() {
    if cfg!(windows) && std::env::var_os(BACKEND).is_none() {
        // SAFETY: the first thing `main` does, before any thread exists to read the environment.
        unsafe { std::env::set_var(BACKEND, "dx12") };
    }
    let dx12 = std::env::var(BACKEND).is_ok_and(|b| b.eq_ignore_ascii_case("dx12"));
    if dx12 && std::env::var_os(PRESENT_MODE).is_none() {
        // SAFETY: as above, before any thread exists.
        unsafe { std::env::set_var(PRESENT_MODE, "mailbox") };
    }
}

/// Puts the window above ordinary programs in line for the CPU, so a build that loads every
/// core (an Angular build, a test run) does not delay the frames. Only above normal: high
/// would let the window starve the system's own work when it spins.
#[cfg(windows)]
fn above_normal_priority() {
    use windows_sys::Win32::System::Threading::{
        ABOVE_NORMAL_PRIORITY_CLASS, GetCurrentProcess, SetPriorityClass,
    };
    // SAFETY: neither call takes a pointer; `GetCurrentProcess` returns a pseudo handle that
    // is valid in this process and is never closed. A failure leaves the priority unchanged.
    unsafe { SetPriorityClass(GetCurrentProcess(), ABOVE_NORMAL_PRIORITY_CLASS) };
}

/// How long a launch waits for another supervisor's window to come back before giving up.
const CLAIM_WAIT: std::time::Duration = std::time::Duration::from_secs(20);

/// The profile's window claim, waiting while another supervisor holds it (it is between a
/// crash and the reopen). `None` when that window came back and took this launch's options.
fn claim_or_hand_over(guard: &crash_guard::Guard, forwarded: &[String]) -> Option<std::fs::File> {
    let started = std::time::Instant::now();
    loop {
        if let Some(held) = supervise::claim(guard) {
            return Some(held);
        }
        if !instance::is_main() {
            eprintln!("hangar-next: the window {:?} is already open", instance::name());
            return None;
        }
        if single::hand_over(forwarded) {
            return None;
        }
        if started.elapsed() > CLAIM_WAIT {
            eprintln!("hangar-next: another hangar-next of this profile is still starting");
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
}

/// wgpu's variable for the graphics API it uses (`dx12`, `vulkan`, `gl`, `metal`).
const BACKEND: &str = "WGPU_BACKEND";

/// iced's variable for how frames reach the screen (`vsync`, `mailbox`, `fifo`, `immediate`...).
const PRESENT_MODE: &str = "ICED_PRESENT_MODE";

/// The profile `HANGAR_PROFILE` names; unset or empty names none.
fn profile_from_env(value: Option<std::ffi::OsString>) -> Option<PathBuf> {
    value.filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// Keeps every panic in `<state>/hangar-next/crash.log` before the default hook prints it,
/// since the window usually runs without a console and a crash would leave no trace.
fn crash_log(profile: Option<&std::path::Path>) {
    let file = hangar_core::config::roots(profile).state.join("hangar-next").join("crash.log");
    gpu_errors::log_to(file.clone());
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let message = match info.payload() {
            p if p.is::<&str>() => p.downcast_ref::<&str>().map(|s| s.to_string()),
            p => p.downcast_ref::<String>().cloned(),
        };
        let place = info.location().map(|l| l.to_string());
        let backtrace = std::backtrace::Backtrace::force_capture().to_string();
        let seconds = hangar_core::ids::now_ms() / 1000;
        let thread = std::thread::current().name().unwrap_or("?").to_string();
        let entry = crash_entry(seconds, &thread, message.as_deref(), place.as_deref(), &backtrace);
        if let Some(dir) = file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let opened = std::fs::OpenOptions::new().create(true).append(true).open(&file);
        if let Ok(mut out) = opened {
            use std::io::Write;
            let _ = out.write_all(entry.as_bytes());
        }
        default(info);
    }));
}

/// One crash as the log keeps it: the UTC time, the thread, the message, where, the backtrace.
fn crash_entry(
    seconds: u64,
    thread: &str,
    message: Option<&str>,
    place: Option<&str>,
    backtrace: &str,
) -> String {
    let message = message.unwrap_or("(no message)");
    let place = place.unwrap_or("(unknown place)");
    format!(
        "=== {} hangar-next {} panicked on thread '{thread}' at {place}
{message}
{}

",
        utc(seconds),
        env!("CARGO_PKG_VERSION"),
        backtrace.trim_end()
    )
}

/// `2026-11-28 14:05:09 UTC` for seconds since 1970.
fn utc(seconds: u64) -> String {
    let days = (seconds / 86_400) as i64;
    let rest = seconds % 86_400;
    // Days to a civil date, Howard Hinnant's algorithm.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let (h, m, s) = (rest / 3600, rest % 3600 / 60, rest % 60);
    format!("{year:04}-{month:02}-{day:02} {h:02}:{m:02}:{s:02} UTC")
}

/// Whether what the window says goes to its log file: when neither output is a terminal, as
/// when it starts from the desktop's launcher. A run with only its errors sent to a file
/// keeps them there.
#[cfg(any(target_os = "linux", test))]
fn logs_to_file(stdout_is_terminal: bool, stderr_is_terminal: bool) -> bool {
    !stdout_is_terminal && !stderr_is_terminal
}

/// Started from the desktop's launcher, standard error goes to the journal or nowhere, so the
/// `hangar-next: ...` lines go to `<state>/hangar-next/hangar-next.log`, as on Windows.
#[cfg(target_os = "linux")]
fn log_without_a_console(profile: Option<&std::path::Path>) {
    use std::io::IsTerminal;
    use std::os::fd::AsRawFd;
    if !logs_to_file(std::io::stdout().is_terminal(), std::io::stderr().is_terminal()) {
        return;
    }
    let dir = hangar_core::config::roots(profile).state.join("hangar-next");
    let _ = std::fs::create_dir_all(&dir);
    let opened =
        std::fs::OpenOptions::new().create(true).append(true).open(dir.join("hangar-next.log"));
    if let Ok(file) = opened {
        // SAFETY: both descriptors are open; dup2 makes 2 a copy of the log file's, and the
        // file is dropped after, which closes only its own descriptor.
        unsafe {
            libc::dup2(file.as_raw_fd(), libc::STDERR_FILENO);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_crash_is_logged_with_its_time_place_message_and_backtrace() {
        let entry = super::crash_entry(
            1_795_874_709,
            "main",
            Some("index out of bounds"),
            Some("src/app.rs:10:5"),
            "   0: hangar_next::main
",
        );
        assert!(entry.starts_with("=== 2026-11-28 "), "{entry}");
        assert!(entry.contains("UTC hangar-next "));
        assert!(entry.contains(
            "panicked on thread 'main' at src/app.rs:10:5
index out of bounds
"
        ));
        assert!(
            entry.ends_with(
                "   0: hangar_next::main

"
            ),
            "{entry:?}"
        );
        let none = super::crash_entry(0, "w", None, None, "");
        assert!(none.starts_with("=== 1970-01-01 00:00:00 UTC"));
        assert!(none.contains(
            "(unknown place)
(no message)"
        ));
        assert_eq!(super::utc(951_782_400), "2000-02-29 00:00:00 UTC");
    }

    #[test]
    fn the_log_file_takes_over_only_with_no_terminal_at_all() {
        assert!(super::logs_to_file(false, false), "started from the launcher");
        assert!(!super::logs_to_file(true, true), "started from a terminal");
        assert!(!super::logs_to_file(true, false), "errors sent to a file stay there");
        assert!(!super::logs_to_file(false, true), "output piped, errors on the terminal");
    }

    #[test]
    fn hangar_profile_names_a_profile_only_when_set() {
        use std::path::PathBuf;
        assert_eq!(super::profile_from_env(None), None);
        assert_eq!(super::profile_from_env(Some("".into())), None);
        assert_eq!(super::profile_from_env(Some("C:/p".into())), Some(PathBuf::from("C:/p")));
    }
}

/// Started from the Start menu or a shortcut there is no console, so what the window says
/// (`hangar-next: ...` lines) goes to `<state>/hangar-next/hangar-next.log` instead.
#[cfg(all(windows, not(debug_assertions)))]
fn log_without_a_console(profile: Option<&std::path::Path>) {
    use std::os::windows::io::IntoRawHandle;
    use windows_sys::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE, SetStdHandle};
    // SAFETY: reads this process's own standard error handle.
    if !unsafe { GetStdHandle(STD_ERROR_HANDLE) }.is_null() {
        return;
    }
    let dir = hangar_core::config::roots(profile).state.join("hangar-next");
    let _ = std::fs::create_dir_all(&dir);
    let opened =
        std::fs::OpenOptions::new().create(true).append(true).open(dir.join("hangar-next.log"));
    if let Ok(file) = opened {
        // SAFETY: the handle is a file this process just opened and never closes; standard
        // error owns it from here on.
        unsafe {
            SetStdHandle(STD_ERROR_HANDLE, file.into_raw_handle());
        }
    }
}

/// A window program has no console, so what it prints (`--help`, the path `--screenshot`
/// saved, errors) would be lost when started from a terminal. Output already sent to a file
/// or a pipe stays there; otherwise it goes to the console of the terminal that started it,
/// when there is one.
#[cfg(all(windows, not(debug_assertions)))]
fn console_of_the_parent() {
    use windows_sys::Win32::System::Console::{
        ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_OUTPUT_HANDLE,
    };
    // SAFETY: both calls take plain values and only read or change this process's own
    // standard handles; a failed attach (no parent console) leaves everything as it was.
    unsafe {
        if GetStdHandle(STD_OUTPUT_HANDLE).is_null() {
            AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}
