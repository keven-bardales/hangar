//! `hangard`, the Hangar session daemon. It owns every terminal and session, so a window can
//! close, crash or be replaced without stopping a single agent. See `docs/daemon.md`.

mod agent;
mod code;
mod config_watch;
mod crews;
mod daemon;
mod events;
mod files;
mod guard;
mod held;
mod live;
mod outbox;
mod phone;
mod render;
mod runs;
mod saves;
mod server;
#[cfg(windows)]
mod speed;
mod titles;
mod typing;

use hangar_core::config::{self, Config};
use hangar_proto::{
    ClientMessage, DaemonMessage, Endpoint, Frame, PROTOCOL, read_frame, write_frame,
};
use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

/// The file a running daemon keeps locked in its state folder, so only one serves it.
const LOCK_FILE: &str = "hangard.lock";

/// How long `hangard stop` waits for the daemon to be gone after it agreed to stop.
const STOP_WAIT: Duration = Duration::from_secs(10);

const USAGE: &str = "usage:
  hangard                          run on the real config and state
  hangard --profile <dir>          run on <dir>/config and <dir>/state instead
  hangard import --profile <dir>   copy the real config.json into <dir>/config
  hangard stop [--profile <dir>]   stop the daemon; refused while a session is awake
  hangard stop --force             stop it anyway, ending every running program
  hangard --help                   show this";

enum Command {
    Run(Option<PathBuf>),
    Import(PathBuf),
    Stop { profile: Option<PathBuf>, force: bool },
    Help,
}

fn parse(args: &[String]) -> Result<Command, String> {
    let mut profile = None;
    let (mut import, mut stop, mut force) = (false, false, false);
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--profile" => match rest.next() {
                Some(dir) if !dir.is_empty() => profile = Some(PathBuf::from(dir)),
                _ => return Err("--profile needs a folder".into()),
            },
            "import" => import = true,
            "stop" => stop = true,
            "--force" => force = true,
            "--help" | "-h" => return Ok(Command::Help),
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    if force && !stop {
        return Err("--force only goes with stop".into());
    }
    match (import, stop, profile) {
        (true, true, _) => Err("import and stop are separate commands".into()),
        (true, false, Some(dir)) => Ok(Command::Import(dir)),
        (true, false, None) => Err("import needs --profile <dir>".into()),
        (false, true, profile) => Ok(Command::Stop { profile, force }),
        (false, false, profile) => Ok(Command::Run(profile)),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = match parse(&args) {
        Ok(command) => command,
        Err(e) => {
            eprintln!("hangard: {e}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match command {
        Command::Help => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        Command::Import(profile) => {
            let from = config::roots(None).config.join("config.json");
            match guard::import_config(&from, &absolute(profile)) {
                Ok(to) => {
                    println!("copied {} to {}", from.display(), to.display());
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("hangard: could not copy {}: {e}", from.display());
                    ExitCode::FAILURE
                }
            }
        }
        Command::Stop { profile, force } => match stop(profile.map(absolute), force) {
            Ok(message) => {
                println!("{message}");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("hangard: {e}");
                ExitCode::FAILURE
            }
        },
        Command::Run(profile) => match run(profile.map(absolute)) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("hangard: {e}");
                ExitCode::FAILURE
            }
        },
    }
}

/// A profile folder as an absolute path, since the sessions it starts run elsewhere.
fn absolute(dir: PathBuf) -> PathBuf {
    std::path::absolute(&dir).unwrap_or(dir)
}

/// The state folder and the endpoint a daemon on `profile` (or the real roots) serves.
fn endpoint(profile: Option<&Path>) -> anyhow::Result<(PathBuf, Endpoint)> {
    if let Some(dir) = profile {
        config::use_profile(dir).map_err(anyhow::Error::msg)?;
    }
    let state = config::state_dir().to_path_buf();
    let user = std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_default();
    let endpoint = Endpoint::for_state(&state, profile.is_none(), &user);
    Ok((state, endpoint))
}

/// Takes the state folder's lock, held until the process ends. Of two daemons started at once
/// only one gets it, and the other leaves having written nothing but the empty lock file.
fn lock_state(state: &Path) -> anyhow::Result<File> {
    std::fs::create_dir_all(state)?;
    let file =
        OpenOptions::new().create(true).truncate(false).write(true).open(state.join(LOCK_FILE))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => {
            anyhow::bail!("another hangard already serves {}", state.display())
        }
        Err(TryLockError::Error(e)) => Err(e.into()),
    }
}

fn run(profile: Option<PathBuf>) -> anyhow::Result<()> {
    let (state, endpoint) = endpoint(profile.as_deref())?;
    config::make_roots_private();
    if server::connect(&endpoint).is_ok() {
        anyhow::bail!("another hangard already serves {}", state.display());
    }
    if profile.is_none() {
        let written = std::fs::read_to_string(hangar_core::control::snapshot_path()).ok();
        if let Some(reason) = guard::live_window(written.as_deref(), hangar_core::ids::now_ms()) {
            anyhow::bail!("{reason}");
        }
    }
    // Lock, then socket, then config: a daemon that loses either race has written nothing.
    let _lock = lock_state(&state)?;
    let listeners = server::listen_all(&endpoint)?;
    config::own_config_file();
    let daemon = daemon::Daemon::new(Config::load_or_seed(), profile.clone());
    eprintln!(
        "hangard: serving {} sessions from {} on {endpoint:?}",
        daemon.lock().sessions.len(),
        config::config_dir().display()
    );
    daemon.start_phone();
    let ticking = daemon.clone();
    files::background("tick", move || {
        let mut times = files::TickTimes::default();
        loop {
            files::tick(&ticking, &mut times);
            std::thread::sleep(files::TICK);
        }
    });
    // Its own loop, the only caller of `drive_follows`, so a session's follows never run twice
    // at once; with nothing starting it returns at once.
    let following = daemon.clone();
    files::background("follows", move || {
        loop {
            following.drive_follows();
            std::thread::sleep(files::FOLLOW_TICK);
        }
    });
    let scanning = daemon.clone();
    files::background("git", move || {
        loop {
            let (repos, known) = {
                let inner = scanning.lock();
                (inner.config.repos.clone(), inner.remotes.clone())
            };
            let scanned = hangar_core::git::scan(&repos);
            // A remote's URL rarely changes, so each repository's is read once; empty for none.
            let found: Vec<(std::path::PathBuf, String)> = repos
                .iter()
                .filter(|repo| !known.contains_key(*repo))
                .map(|repo| (repo.clone(), hangar_core::git::remote_url(repo).unwrap_or_default()))
                .collect();
            {
                let mut inner = scanning.lock();
                inner.repos = scanned;
                inner.remotes.extend(found);
            }
            std::thread::sleep(files::GIT_REFRESH);
        }
    });
    let looking = daemon.clone();
    files::background("pull requests", move || files::look_up_prs(&looking));
    let reading = daemon.clone();
    files::background("links", move || titles::keep_reading(&reading));
    let sparing = daemon.clone();
    files::background("spares", move || files::keep_spares(&sparing));
    let watching = daemon.clone();
    files::background("runs", move || runs::keep_watching(&watching));
    let routing = daemon.clone();
    files::background("servers", move || files::read_servers(&routing));
    let editing = daemon.clone();
    files::background("config", move || config_watch::keep_watching(&editing));
    #[cfg(windows)]
    files::background("speed", speed::keep_fast);
    server::serve_all(daemon, listeners)?;
    Ok(())
}

/// Asks the daemon on `profile` (or the real roots) to stop, and waits until it is gone.
fn stop(profile: Option<PathBuf>, force: bool) -> anyhow::Result<String> {
    let (state, endpoint) = endpoint(profile.as_deref())?;
    let Ok(stream) = server::connect(&endpoint) else {
        anyhow::bail!("no hangard serves {}", state.display());
    };
    let mut io = &stream;
    let hello =
        ClientMessage::Hello { protocol: PROTOCOL, client: "hangard stop".into(), window: false };
    write_frame(&mut io, &Frame::Message(hello))?;
    write_frame(&mut io, &Frame::Message(ClientMessage::Stop { id: 1, force }))?;
    loop {
        match read_frame::<_, DaemonMessage>(&mut io)? {
            Some(Frame::Message(DaemonMessage::Done { id: 1, ok, message })) => {
                if !ok {
                    anyhow::bail!("{message}");
                }
                break;
            }
            Some(Frame::Message(DaemonMessage::Refused { reason })) => anyhow::bail!("{reason}"),
            Some(_) => {}
            None => anyhow::bail!("the daemon closed the connection before answering"),
        }
    }
    drop(stream);
    let until = Instant::now() + STOP_WAIT;
    while server::connect(&endpoint).is_ok() {
        if Instant::now() > until {
            anyhow::bail!("the daemon agreed to stop but still answers after {STOP_WAIT:?}");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(format!("stopped the hangard serving {}", state.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_command_line_names_a_profile_or_the_real_roots() {
        assert!(matches!(parse(&args(&[])), Ok(Command::Run(None))));
        assert!(
            matches!(parse(&args(&["--profile", "/p"])), Ok(Command::Run(Some(p))) if p == Path::new("/p"))
        );
        assert!(matches!(parse(&args(&["import", "--profile", "/p"])), Ok(Command::Import(_))));
        assert_eq!(parse(&args(&["import"])).err(), Some("import needs --profile <dir>".into()));
        assert!(parse(&args(&["--profile"])).is_err());
        assert!(parse(&args(&["--wat"])).is_err());
        assert!(matches!(
            parse(&args(&["stop"])),
            Ok(Command::Stop { profile: None, force: false })
        ));
        assert!(matches!(
            parse(&args(&["stop", "--force", "--profile", "/p"])),
            Ok(Command::Stop { profile: Some(_), force: true })
        ));
        assert!(parse(&args(&["--force"])).is_err());
    }
}
