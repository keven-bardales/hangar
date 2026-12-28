//! What starts `hangard` at sign-in on Windows: it runs `hangard.exe`, next to it, with a console
//! nobody sees, and keeps what the daemon prints in `<state>/hangard.log`, the previous run's in
//! `hangard.log.1`. `hangard` stays a console program, so `hangard stop` and `hangard import`
//! print in a terminal and the programs the daemon runs share its hidden console instead of each
//! opening a window.
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::path::PathBuf;

/// The state folder the daemon started with `args` serves, where its log goes.
fn state_for(args: &[String]) -> PathBuf {
    let profile = args.windows(2).find(|pair| pair[0] == "--profile").map(|pair| &pair[1]);
    let profile = profile.filter(|dir| !dir.is_empty()).map(PathBuf::from);
    let profile = profile.map(|dir| std::path::absolute(&dir).unwrap_or(dir));
    hangar_core::config::roots(profile.as_deref()).state
}

/// This run's empty log in `state`, after the last run's is moved to `hangard.log.1`: a
/// stall seen before a restart is still there to read after it.
fn open_log(state: &std::path::Path) -> Option<std::fs::File> {
    let log = state.join("hangard.log");
    // Nothing to keep the first time, and a failed move only loses the old log.
    let _ = std::fs::rename(&log, state.join("hangard.log.1"));
    std::fs::File::create(log).ok()
}

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Ok(own) = std::env::current_exe() else { return std::process::ExitCode::FAILURE };
    let name = if cfg!(windows) { "hangard.exe" } else { "hangard" };
    let mut command = std::process::Command::new(own.with_file_name(name));
    command.args(&args).stdin(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW, spelled out to spare the daemon a dependency on windows-sys.
        command.creation_flags(0x0800_0000);
    }
    let state = state_for(&args);
    if std::fs::create_dir_all(&state).is_ok()
        && let Some(log) = open_log(&state)
    {
        if let Ok(copy) = log.try_clone() {
            command.stdout(copy);
        }
        command.stderr(log);
    }
    match command.spawn() {
        Ok(_) => std::process::ExitCode::SUCCESS,
        Err(_) => std::process::ExitCode::FAILURE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_previous_log_is_kept_as_log_1_and_the_new_one_starts_empty() {
        let dir = std::env::temp_dir().join(format!("hangardw-log-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("hangard.log.1"), "oldest").unwrap();
        std::fs::write(dir.join("hangard.log"), "slow tick").unwrap();
        let log = open_log(&dir);
        let read = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap_or_default();
        let (kept, fresh) = (read("hangard.log.1"), read("hangard.log"));
        drop(log);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(kept, "slow tick", "the last run's log is kept");
        assert_eq!(fresh, "", "this run's log starts empty");
    }

    #[test]
    fn the_log_goes_to_the_state_folder_the_daemon_serves() {
        let real = hangar_core::config::roots(None).state;
        assert_eq!(state_for(&[]), real);
        assert_eq!(state_for(&["--profile".into()]), real);
        assert_eq!(state_for(&["--profile".into(), String::new()]), real);
        let dir = std::env::temp_dir().join("hangardw-profile");
        let args = ["--profile".to_string(), dir.to_string_lossy().into_owned()];
        assert_eq!(state_for(&args), dir.join("state"));
    }
}
