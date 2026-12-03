//! The microphone, written to a wav the way whisper wants it: one channel, 16 kHz, 16 bit.

use std::path::Path;

#[cfg(unix)]
pub struct Recorder(std::process::Child);

#[cfg(unix)]
impl Recorder {
    pub fn start(wav: &Path) -> Result<Recorder, String> {
        std::process::Command::new("pw-record")
            .args(["--rate", "16000", "--channels", "1", "--format", "s16"])
            .arg(wav)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map(Recorder)
            .map_err(|_| "no pude abrir el micrófono (¿está pw-record?)".to_string())
    }

    /// Asks the recorder to stop the way it expects, so it finishes the file it was writing.
    ///
    /// Killed outright it leaves a wav whose header lies about its length, and the engine then
    /// hears nothing. `SIGINT` is what `pw-record` ends cleanly on. This waits, so call it off
    /// the main thread.
    pub fn finish(mut self) -> Result<(), String> {
        let pid = self.0.id() as libc::pid_t;
        // SAFETY: the pid is this child's, taken from the handle that is still alive here, and
        // the signal is the one its own documentation names for a clean stop.
        unsafe {
            libc::kill(pid, libc::SIGINT);
        }
        // It has a moment to write the header; after that it is not going to.
        for _ in 0..40 {
            match self.0.try_wait() {
                Ok(Some(_)) => return Ok(()),
                Ok(None) => std::thread::sleep(std::time::Duration::from_millis(50)),
                Err(_) => break,
            }
        }
        let _ = self.0.kill();
        let _ = self.0.wait();
        Ok(())
    }
}

/// Windows records through MCI, whose devices belong to the thread that opened them, so one
/// thread lives as long as the recording.
#[cfg(windows)]
pub struct Recorder {
    stop: std::sync::mpsc::Sender<()>,
    done: std::sync::mpsc::Receiver<Result<(), String>>,
}

#[cfg(windows)]
impl Recorder {
    pub fn start(wav: &Path) -> Result<Recorder, String> {
        use std::sync::mpsc::channel;
        let (stop, stopped) = channel();
        let (started_tx, started) = channel();
        let (done_tx, done) = channel();
        let save = format!("save hangar \"{}\" wait", wav.display());
        std::thread::spawn(move || {
            let begun = mci("open new type waveaudio alias hangar")
                .and_then(|()| {
                    mci("set hangar time format ms bitspersample 16 channels 1 \
                         samplespersec 16000 bytespersec 32000 alignment 2 wait")
                })
                .and_then(|()| mci("record hangar"));
            let ok = begun.is_ok();
            let _ = started_tx.send(begun);
            if ok {
                let _ = stopped.recv();
                let saved = mci("stop hangar wait").and_then(|()| mci(&save));
                let _ = done_tx.send(saved);
            }
            let _ = mci("close hangar wait");
        });
        match started.recv() {
            Ok(Ok(())) => Ok(Recorder { stop, done }),
            Ok(Err(error)) => Err(format!("no pude abrir el micrófono: {error}")),
            Err(_) => Err("no pude abrir el micrófono".into()),
        }
    }

    /// Stops and writes the file. This waits, so call it off the main thread.
    pub fn finish(self) -> Result<(), String> {
        let _ = self.stop.send(());
        self.done.recv().unwrap_or_else(|_| Err("la grabación se cortó".into()))
    }
}

#[cfg(windows)]
fn mci(command: &str) -> Result<(), String> {
    use windows_sys::Win32::Media::Multimedia::{mciGetErrorStringW, mciSendStringW};
    let wide: Vec<u16> = command.encode_utf16().chain([0]).collect();
    // SAFETY: the command ends in a zero, and no answer buffer or window is given.
    let code =
        unsafe { mciSendStringW(wide.as_ptr(), std::ptr::null_mut(), 0, std::ptr::null_mut()) };
    if code == 0 {
        return Ok(());
    }
    let mut text = [0u16; 256];
    // SAFETY: the buffer is live and of the length given.
    unsafe { mciGetErrorStringW(code, text.as_mut_ptr(), text.len() as u32) };
    let end = text.iter().position(|u| *u == 0).unwrap_or(text.len());
    Err(String::from_utf16_lossy(&text[..end]))
}
