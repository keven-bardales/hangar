//! Running the programs speech needs so that one call stops them all at once, and playing a
//! WAV through the speakers.

use anyhow::{Context, Result, bail};
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// How often a running program and a playing sound look at the stop flag.
const POLL: Duration = Duration::from_millis(25);

/// The longest a speech program may run, a network call included.
pub const PROGRAM_LIMIT: Duration = Duration::from_secs(180);

/// One utterance's stop button, shared by every thread working on it: setting it kills the
/// program each one runs and silences what plays, within [`POLL`].
#[derive(Debug, Default)]
pub struct Stop {
    stopped: AtomicBool,
}

/// What a program wrote, once it ended.
#[derive(Debug, Default)]
pub struct Output {
    pub ok: bool,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

impl Stop {
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
    }

    pub fn stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }

    /// Fails when stopped, so a pipeline ends at its next step.
    pub fn check(&self) -> Result<()> {
        match self.stopped() {
            true => bail!("stopped"),
            false => Ok(()),
        }
    }

    /// Sleeps `wait`, or less when stopped first. `true` when it slept the whole time.
    pub fn sleep(&self, wait: Duration) -> bool {
        let until = Instant::now() + wait;
        while Instant::now() < until {
            if self.stopped() {
                return false;
            }
            std::thread::sleep(POLL.min(until - Instant::now()));
        }
        !self.stopped()
    }

    /// Runs `command` with `stdin` written to it and its output read, killing it when this
    /// stops or when it outlives [`PROGRAM_LIMIT`].
    pub fn run(&self, command: &mut Command, stdin: &[u8]) -> Result<Output> {
        self.check()?;
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        // Its own group, so a stop reaches what a shell line started too.
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(command, 0);
        let mut child = command.spawn().context("could not start the program")?;
        let mut input = child.stdin.take();
        let stdin = stdin.to_vec();
        let writer = std::thread::spawn(move || {
            if let Some(pipe) = input.as_mut() {
                let _ = pipe.write_all(&stdin);
            }
        });
        let read = |pipe: Option<Box<dyn Read + Send>>| {
            std::thread::spawn(move || {
                let mut bytes = Vec::new();
                if let Some(mut pipe) = pipe {
                    let _ = pipe.read_to_end(&mut bytes);
                }
                bytes
            })
        };
        let out = read(child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
        let err = read(child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
        let started = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait().context("could not wait for the program")? {
                break Some(status);
            }
            if self.stopped() || started.elapsed() > PROGRAM_LIMIT {
                kill_tree(&mut child);
                break None;
            }
            std::thread::sleep(POLL);
        };
        if status.is_none() {
            // A grandchild may still hold the pipes; its readers end on their own.
            return match self.stopped() {
                true => Err(anyhow::anyhow!("stopped")),
                false => bail!("the program took longer than {} s", PROGRAM_LIMIT.as_secs()),
            };
        }
        let _ = writer.join();
        let stdout = out.join().unwrap_or_default();
        let stderr = err.join().unwrap_or_default();
        match status {
            Some(status) => Ok(Output { ok: status.success(), stdout, stderr }),
            None if self.stopped() => bail!("stopped"),
            None => bail!("the program took longer than {} s", PROGRAM_LIMIT.as_secs()),
        }
    }
}

/// Kills `child` and everything it started.
fn kill_tree(child: &mut std::process::Child) {
    #[cfg(unix)]
    if let Ok(group) = libc::pid_t::try_from(child.id()) {
        // SAFETY: the group was made for this child at spawn and holds only what it started.
        unsafe { libc::kill(-group, libc::SIGKILL) };
    }
    #[cfg(windows)]
    {
        let _ = crate::platform::command("taskkill")
            .args(["/T", "/F", "/PID", &child.id().to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Plays a WAV to its end or until stopped. A seam, so tests play nothing.
pub trait Play: Send + Sync {
    fn play(&self, wav: &Path, stop: &Stop) -> Result<()>;
}

/// The system's speakers: `PlaySound` on Windows, `afplay` on macOS, and on Linux the first of
/// `pw-play`, `paplay` and `aplay` that runs.
pub struct SystemPlayer;

impl Play for SystemPlayer {
    #[cfg(windows)]
    fn play(&self, wav: &Path, stop: &Stop) -> Result<()> {
        use windows_sys::Win32::Media::Audio::{
            PlaySoundW, SND_ASYNC, SND_FILENAME, SND_NODEFAULT,
        };
        let bytes =
            std::fs::read(wav).with_context(|| format!("could not read {}", wav.display()))?;
        let length = super::wav::duration_ms(&bytes).context("not a WAV file")?;
        let path: Vec<u16> = wav.as_os_str().to_string_lossy().encode_utf16().chain([0]).collect();
        // SAFETY: `path` is a NUL-terminated UTF-16 string alive for the call, which copies the
        // name and loads the file before returning; no module handle is passed.
        let ok = unsafe {
            PlaySoundW(
                path.as_ptr(),
                std::ptr::null_mut(),
                SND_FILENAME | SND_ASYNC | SND_NODEFAULT,
            )
        };
        if ok == 0 {
            bail!("Windows could not play {}", wav.display());
        }
        let finished = stop.sleep(Duration::from_millis(length + 60));
        if !finished {
            // SAFETY: a null sound stops whatever this process plays; no pointer is read.
            unsafe { PlaySoundW(std::ptr::null(), std::ptr::null_mut(), 0) };
        }
        Ok(())
    }

    #[cfg(not(windows))]
    fn play(&self, wav: &Path, stop: &Stop) -> Result<()> {
        let players: &[&str] =
            if cfg!(target_os = "macos") { &["afplay"] } else { &["pw-play", "paplay", "aplay"] };
        let mut last = None;
        for player in players {
            let mut command = crate::platform::command(player);
            command.arg(wav);
            match stop.run(&mut command, &[]) {
                Ok(out) if out.ok => return Ok(()),
                Ok(out) => last = Some(String::from_utf8_lossy(&out.stderr).trim().to_string()),
                Err(e) if stop.stopped() => return Err(e),
                Err(e) => last = Some(format!("{player}: {e:#}")),
            }
        }
        bail!("no player could play the audio: {}", last.unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn shell(script: &str) -> Command {
        let mut command = match cfg!(windows) {
            true => {
                let mut c = crate::platform::command("cmd");
                c.args(["/C", script]);
                c
            }
            false => {
                let mut c = crate::platform::command("sh");
                c.args(["-c", script]);
                c
            }
        };
        command.env("HANGAR_TEST", "1");
        command
    }

    #[test]
    fn a_program_gets_its_input_and_gives_its_output() {
        let stop = Stop::default();
        let script = if cfg!(windows) { "more" } else { "cat" };
        let out = stop.run(&mut shell(script), b"hola\n").unwrap();
        assert!(out.ok);
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "hola");
    }

    #[test]
    fn stopping_kills_a_running_program_at_once() {
        let stop = Arc::new(Stop::default());
        let other = stop.clone();
        let stopper = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            other.stop();
        });
        let started = Instant::now();
        let script = if cfg!(windows) { "ping -n 30 127.0.0.1 >NUL" } else { "sleep 30" };
        let result = stop.run(&mut shell(script), &[]);
        stopper.join().unwrap();
        assert!(result.is_err(), "a stopped program is an error");
        assert!(started.elapsed() < Duration::from_secs(5), "it was killed, not waited for");
        assert!(stop.run(&mut shell("echo late"), &[]).is_err(), "nothing starts once stopped");
        assert!(!stop.sleep(Duration::from_secs(5)));
    }
}
