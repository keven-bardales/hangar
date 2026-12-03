//! Keeping the laptop running with the lid closed, only while the user turns it on ("☕").
//!
//! On Linux, systemd-logind suspends on lid close unless someone holds a `handle-lid-switch`
//! inhibitor. Hangar holds one through `systemd-inhibit`, running `cat` on a pipe only Hangar
//! writes to: when the hold is dropped, or Hangar exits for any reason, the pipe closes, `cat`
//! ends and the inhibitor with it, so a crash never leaves the lid ignored.
//!
//! On Windows the machine is asked not to sleep from inactivity while the hold lasts. Closing
//! the lid is a separate power setting a program cannot override, and the switch says so.
//! Windows keeps that request per thread, so a hold owns a thread that keeps it.

#[cfg(unix)]
pub use logind::{Hold, hold_lid};
#[cfg(windows)]
pub use windows::{Hold, hold_lid};

#[cfg(unix)]
mod logind {
    use anyhow::{Context, Result};
    use std::process::{Child, Stdio};

    /// What keeps the lid switch ignored: dropping it lets go.
    pub struct Hold(Child);

    impl Drop for Hold {
        fn drop(&mut self) {
            // Closing the pipe alone ends `cat`; killing makes sure, waiting reaps it.
            drop(self.0.stdin.take());
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// Asks logind to stop handling the lid switch until the hold is dropped.
    pub fn hold_lid() -> Result<Hold> {
        let mut child = crate::platform::command("systemd-inhibit")
            .args([
                "--what=handle-lid-switch",
                "--who=Hangar",
                "--why=Los agentes siguen trabajando con la tapa cerrada",
                "--mode=block",
                "cat",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| match crate::platform::helpers::is_missing(&e) {
                true => {
                    anyhow::anyhow!(crate::platform::helpers::missing_message("systemd-inhibit"))
                }
                false => anyhow::Error::new(e).context("running systemd-inhibit"),
            })?;
        // A refused inhibitor makes systemd-inhibit exit at once with the reason.
        std::thread::sleep(std::time::Duration::from_millis(150));
        if let Some(status) = child.try_wait().context("watching systemd-inhibit")? {
            let mut why = String::new();
            if let Some(mut err) = child.stderr.take() {
                let _ = std::io::Read::read_to_string(&mut err, &mut why);
            }
            anyhow::bail!("systemd-inhibit ended ({status}): {}", why.trim());
        }
        Ok(Hold(child))
    }
}

#[cfg(windows)]
mod windows {
    use std::sync::mpsc::{Sender, channel};
    use std::thread::JoinHandle;
    use windows_sys::Win32::System::Power::{
        ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
    };

    /// Dropping it lets the machine sleep again.
    pub struct Hold {
        release: Option<Sender<()>>,
        thread: Option<JoinHandle<()>>,
    }

    impl Drop for Hold {
        fn drop(&mut self) {
            drop(self.release.take());
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    pub fn hold_lid() -> anyhow::Result<Hold> {
        let (release, released) = channel::<()>();
        let (answer, answered) = channel::<bool>();
        let thread = std::thread::Builder::new().name("hangar lid".into()).spawn(move || {
            // SAFETY: plain call with no pointers.
            let before = unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
            let _ = answer.send(before != 0);
            // Blocks until the hold is dropped, which closes the channel.
            let _ = released.recv();
            // SAFETY: plain call with no pointers.
            unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
        })?;
        let hold = Hold { release: Some(release), thread: Some(thread) };
        anyhow::ensure!(answered.recv().unwrap_or(false), "Windows no aceptó el pedido");
        Ok(hold)
    }
}

#[cfg(test)]
mod tests {
    /// Needs logind on Linux, so it runs only on request: `cargo test -- --ignored`.
    #[cfg(unix)]
    #[test]
    #[ignore]
    fn holding_the_lid_lists_hangar_until_dropped() {
        let listed = || {
            let out = crate::platform::command("systemd-inhibit")
                .arg("--list")
                .output()
                .expect("systemd-inhibit runs");
            String::from_utf8_lossy(&out.stdout)
                .lines()
                .any(|line| line.starts_with("Hangar") && line.contains("handle-lid-switch"))
        };
        let hold = super::hold_lid().expect("logind grants the inhibitor");
        assert!(listed());
        drop(hold);
        assert!(!listed());
    }

    #[cfg(windows)]
    #[test]
    fn a_hold_is_taken_and_let_go() {
        let hold = super::hold_lid().expect("Windows takes the request");
        drop(hold);
    }
}
