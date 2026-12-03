//! Listening: the microphone as a stream of 16 kHz mono samples ([`Mic`]), and voice activity
//! detection ([`Vad`]) that says when the user started and stopped talking, so a spoken turn
//! ends on silence with no key to press.

use super::play::Stop;
use anyhow::{Context, Result};
use std::collections::VecDeque;

/// Samples per second of everything heard: what speech-to-text services expect.
pub const RATE: u32 = 16_000;

/// One analysis frame: 30 ms.
pub const FRAME: usize = 480;

/// How long a silence ends a turn. Long enough for a breath between two sentences.
pub const END_SILENCE_MS: u64 = 900;

/// Speech this short is a cough or a click, not a turn.
pub const MIN_SPEECH_MS: u64 = 250;

/// The longest turn kept; a microphone left open on a meeting ends here.
pub const MAX_TURN_MS: u64 = 60_000;

/// Audio kept from before the voice was detected, so the first syllable is not cut.
pub const PRE_ROLL_MS: u64 = 300;

/// The quietest level counted as a voice, whatever the room's noise. On the 0..32768 scale of
/// 16-bit samples, about -45 dBFS.
const MIN_LEVEL: f64 = 180.0;

/// How far above the room's noise a voice must be.
const OVER_NOISE: f64 = 3.0;

/// While Hangar itself speaks, the speakers reach the microphone; the user must be this much
/// louder still to interrupt.
const OVER_PLAYBACK: f64 = 3.0;

/// The microphone, or anything that hands out samples like it.
pub trait Mic: Send {
    /// Fills `samples` with what was heard and returns how many; blocks until some arrive. `0`
    /// means the microphone ended.
    fn read(&mut self, samples: &mut [i16]) -> Result<usize>;
}

/// What a frame changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heard {
    Nothing,
    /// The user started talking.
    Started,
    /// The user stopped: the turn is complete.
    Ended,
}

/// Voice activity detection by loudness against a noise floor that follows the room.
#[derive(Clone, Debug)]
pub struct Vad {
    noise: f64,
    talking: bool,
    loud_frames: u32,
    quiet_ms: u64,
    speech_ms: u64,
    end_silence_ms: u64,
}

impl Default for Vad {
    fn default() -> Vad {
        Vad::new(END_SILENCE_MS)
    }
}

/// The loudness of a frame: its root mean square.
pub fn level(frame: &[i16]) -> f64 {
    if frame.is_empty() {
        return 0.0;
    }
    let sum: f64 = frame.iter().map(|s| f64::from(*s) * f64::from(*s)).sum();
    (sum / frame.len() as f64).sqrt()
}

impl Vad {
    pub fn new(end_silence_ms: u64) -> Vad {
        Vad {
            noise: MIN_LEVEL / OVER_NOISE,
            talking: false,
            loud_frames: 0,
            quiet_ms: 0,
            speech_ms: 0,
            end_silence_ms,
        }
    }

    pub fn talking(&self) -> bool {
        self.talking
    }

    /// Takes one [`FRAME`]; `playing` says Hangar is speaking through the speakers now.
    pub fn frame(&mut self, frame: &[i16], playing: bool) -> Heard {
        let ms = frame.len() as u64 * 1000 / u64::from(RATE);
        let level = level(frame);
        let mut threshold = (self.noise * OVER_NOISE).max(MIN_LEVEL);
        if playing {
            threshold *= OVER_PLAYBACK;
        }
        let loud = level > threshold;
        if !self.talking {
            // The floor follows the room while nobody talks, slowly up and quickly down.
            let rate = if level > self.noise { 0.02 } else { 0.2 };
            if !loud {
                self.noise += (level - self.noise) * rate;
            }
            self.loud_frames = if loud { self.loud_frames + 1 } else { 0 };
            // Three loud frames in a row, 90 ms, are a voice and not a click.
            if self.loud_frames >= 3 {
                self.talking = true;
                self.quiet_ms = 0;
                self.speech_ms = ms * 3;
                return Heard::Started;
            }
            return Heard::Nothing;
        }
        if loud {
            self.quiet_ms = 0;
            self.speech_ms += ms;
        } else {
            self.quiet_ms += ms;
        }
        if self.quiet_ms >= self.end_silence_ms {
            self.talking = false;
            self.loud_frames = 0;
            let long_enough = self.speech_ms >= MIN_SPEECH_MS;
            self.speech_ms = 0;
            return if long_enough { Heard::Ended } else { Heard::Nothing };
        }
        Heard::Nothing
    }
}

/// What [`listen`] ended with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Turn {
    /// A whole spoken turn.
    Said(Vec<i16>),
    /// Stopped before anything was said.
    Stopped,
}

/// Reads `mic` until the user has spoken and gone quiet, and returns what was said. `started`
/// runs once when the voice begins, to cut what Hangar is saying; `playing` says whether
/// Hangar speaks now. With `held`, the turn ends only on `stop` (push to talk).
pub fn listen(
    mic: &mut dyn Mic,
    stop: &Stop,
    playing: &dyn Fn() -> bool,
    started: &dyn Fn(),
    held: bool,
) -> Result<Turn> {
    let mut vad = Vad::default();
    let pre_roll = (PRE_ROLL_MS * u64::from(RATE) / 1000) as usize;
    let max = (MAX_TURN_MS * u64::from(RATE) / 1000) as usize;
    let mut before: VecDeque<i16> = VecDeque::with_capacity(pre_roll + FRAME);
    let mut said: Vec<i16> = Vec::new();
    let mut frame = Vec::with_capacity(FRAME);
    let mut buf = [0i16; FRAME];
    let mut talking = held;
    if held {
        started();
    }
    loop {
        if stop.stopped() {
            return Ok(match (held, said.is_empty()) {
                (true, false) => Turn::Said(said),
                _ => Turn::Stopped,
            });
        }
        let n = mic.read(&mut buf).context("could not read the microphone")?;
        if n == 0 {
            return Ok(if said.is_empty() { Turn::Stopped } else { Turn::Said(said) });
        }
        for sample in &buf[..n] {
            frame.push(*sample);
            if frame.len() < FRAME {
                continue;
            }
            if talking {
                said.extend_from_slice(&frame);
            } else {
                before.extend(frame.iter().copied());
                while before.len() > pre_roll + FRAME {
                    before.pop_front();
                }
            }
            match (held, vad.frame(&frame, playing())) {
                (false, Heard::Started) => {
                    talking = true;
                    said.extend(before.drain(..));
                    started();
                }
                (false, Heard::Ended) => return Ok(Turn::Said(said)),
                _ => {}
            }
            frame.clear();
            if said.len() >= max {
                return Ok(Turn::Said(said));
            }
        }
    }
}

/// The microphone of this machine.
pub fn open_mic() -> Result<Box<dyn Mic>> {
    #[cfg(windows)]
    {
        Ok(Box::new(wave_in::WaveIn::open()?))
    }
    #[cfg(unix)]
    {
        ProgramMic::open().map(|m| Box::new(m) as Box<dyn Mic>)
    }
}

/// A recording program that writes raw 16-bit 16 kHz mono samples to its output: PipeWire,
/// PulseAudio, ALSA, then SoX and ffmpeg for macOS.
#[cfg(unix)]
pub struct ProgramMic {
    child: std::process::Child,
    out: std::process::ChildStdout,
}

#[cfg(unix)]
const RECORDERS: &[&[&str]] = &[
    &["pw-record", "--raw", "--rate", "16000", "--channels", "1", "--format", "s16", "-"],
    &["parec", "--raw", "--rate=16000", "--channels=1", "--format=s16le"],
    &["arecord", "-q", "-t", "raw", "-f", "S16_LE", "-r", "16000", "-c", "1"],
    &["rec", "-q", "-t", "raw", "-r", "16000", "-e", "signed", "-b", "16", "-c", "1", "-"],
    &[
        "ffmpeg",
        "-loglevel",
        "quiet",
        "-f",
        "avfoundation",
        "-i",
        ":0",
        "-ac",
        "1",
        "-ar",
        "16000",
        "-f",
        "s16le",
        "-",
    ],
];

#[cfg(unix)]
impl ProgramMic {
    fn open() -> Result<ProgramMic> {
        use std::io::Read;
        use std::process::Stdio;
        for argv in RECORDERS {
            let Ok(mut child) = crate::platform::command(argv[0])
                .args(&argv[1..])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
            else {
                continue;
            };
            let Some(mut out) = child.stdout.take() else { continue };
            // A recorder that cannot open the device exits at once with nothing written.
            let mut first = [0u8; 2];
            if out.read_exact(&mut first).is_ok() {
                return Ok(ProgramMic { child, out });
            }
            let _ = child.kill();
            let _ = child.wait();
        }
        anyhow::bail!("no pude abrir el micrófono: instalá pw-record, parec, arecord, sox o ffmpeg")
    }
}

#[cfg(unix)]
impl Mic for ProgramMic {
    fn read(&mut self, samples: &mut [i16]) -> Result<usize> {
        use std::io::Read;
        let mut bytes = vec![0u8; samples.len() * 2];
        let mut n = self.out.read(&mut bytes)?;
        if n == 0 {
            return Ok(0);
        }
        // A sample split across two reads gets its second byte now.
        if n % 2 == 1 {
            if self.out.read_exact(&mut bytes[n..n + 1]).is_err() {
                return Ok(0);
            }
            n += 1;
        }
        for (slot, pair) in samples.iter_mut().zip(bytes[..n].chunks_exact(2)) {
            *slot = i16::from_le_bytes([pair[0], pair[1]]);
        }
        Ok(n / 2)
    }
}

#[cfg(unix)]
impl Drop for ProgramMic {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The microphone through the Windows `waveIn` functions, which hand out buffers as they fill.
#[cfg(windows)]
mod wave_in {
    use super::{FRAME, Mic, RATE};
    use anyhow::{Result, bail};
    use std::collections::VecDeque;
    use windows_sys::Win32::Media::Audio::{
        CALLBACK_NULL, HWAVEIN, WAVE_FORMAT_PCM, WAVE_MAPPER, WAVEFORMATEX, WAVEHDR, WHDR_DONE,
        waveInAddBuffer, waveInClose, waveInOpen, waveInPrepareHeader, waveInReset, waveInStart,
        waveInUnprepareHeader,
    };

    /// Buffers in flight; four of 100 ms each.
    const BUFFERS: usize = 4;
    const BUFFER_SAMPLES: usize = FRAME * 10 / 3;

    pub struct WaveIn {
        handle: HWAVEIN,
        /// Allocated once and never resized: Windows holds pointers into both.
        headers: Box<[WAVEHDR]>,
        data: Box<[i16]>,
        next: usize,
        ready: VecDeque<i16>,
    }

    // SAFETY: the handle and buffers are used only by the thread that owns this value; Windows
    // writes the buffers on its own, which the WHDR_DONE flag orders.
    unsafe impl Send for WaveIn {}

    impl WaveIn {
        pub fn open() -> Result<WaveIn> {
            let format = WAVEFORMATEX {
                wFormatTag: WAVE_FORMAT_PCM as u16,
                nChannels: 1,
                nSamplesPerSec: RATE,
                nAvgBytesPerSec: RATE * 2,
                nBlockAlign: 2,
                wBitsPerSample: 16,
                cbSize: 0,
            };
            let mut handle: HWAVEIN = std::ptr::null_mut();
            // SAFETY: `handle` is a valid out pointer and `format` lives through the call; no
            // callback is asked for, so nothing is called back.
            let opened =
                unsafe { waveInOpen(&mut handle, WAVE_MAPPER, &format, 0, 0, CALLBACK_NULL) };
            if opened != 0 {
                bail!("no pude abrir el micrófono (waveIn {opened})");
            }
            let mut data = vec![0i16; BUFFERS * BUFFER_SAMPLES].into_boxed_slice();
            let headers = data
                .as_chunks_mut::<BUFFER_SAMPLES>()
                .0
                .iter_mut()
                .map(|buffer| {
                    // SAFETY: an all-zero WAVEHDR is its documented empty state.
                    let mut header: WAVEHDR = unsafe { std::mem::zeroed() };
                    header.lpData = buffer.as_mut_ptr().cast();
                    header.dwBufferLength = (BUFFER_SAMPLES * 2) as u32;
                    header
                })
                .collect();
            let mut mic = WaveIn { handle, headers, data, next: 0, ready: VecDeque::new() };
            for index in 0..BUFFERS {
                mic.queue(index)?;
            }
            // SAFETY: the device was opened above.
            if unsafe { waveInStart(mic.handle) } != 0 {
                bail!("no pude empezar a grabar");
            }
            Ok(mic)
        }

        fn queue(&mut self, index: usize) -> Result<()> {
            let size = std::mem::size_of::<WAVEHDR>() as u32;
            let header: *mut WAVEHDR = &mut self.headers[index];
            // SAFETY: the header and its buffer are in fixed allocations, so they stay put while Windows fills
            // them, and they outlive the device, which Drop resets before freeing them.
            let ok = unsafe {
                waveInPrepareHeader(self.handle, header, size) == 0
                    && waveInAddBuffer(self.handle, header, size) == 0
            };
            if !ok {
                bail!("no pude preparar la grabación");
            }
            Ok(())
        }
    }

    impl Mic for WaveIn {
        fn read(&mut self, samples: &mut [i16]) -> Result<usize> {
            while self.ready.is_empty() {
                let index = self.next;
                let header: *const WAVEHDR = &self.headers[index];
                // SAFETY: the header is alive and boxed; the struct is packed, so the field is
                // read unaligned. Windows sets WHDR_DONE once it is done with the buffer.
                let flags = unsafe { std::ptr::addr_of!((*header).dwFlags).read_unaligned() };
                if flags & WHDR_DONE == 0 {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                    continue;
                }
                let filled = self.headers[index].dwBytesRecorded as usize / 2;
                let start = index * BUFFER_SAMPLES;
                self.ready
                    .extend(self.data[start..start + filled.min(BUFFER_SAMPLES)].iter().copied());
                let size = std::mem::size_of::<WAVEHDR>() as u32;
                let raw: *mut WAVEHDR = &mut self.headers[index];
                // SAFETY: the buffer is done, so Windows no longer touches it.
                unsafe { waveInUnprepareHeader(self.handle, raw, size) };
                self.headers[index].dwFlags = 0;
                self.queue(index)?;
                self.next = (index + 1) % BUFFERS;
            }
            let n = samples.len().min(self.ready.len());
            for (slot, sample) in samples.iter_mut().zip(self.ready.drain(..n)) {
                *slot = sample;
            }
            Ok(n)
        }
    }

    impl Drop for WaveIn {
        fn drop(&mut self) {
            let size = std::mem::size_of::<WAVEHDR>() as u32;
            // SAFETY: reset returns every buffer to this process before they are unprepared and
            // freed, and the device is closed once.
            unsafe {
                waveInReset(self.handle);
                for header in self.headers.iter_mut() {
                    waveInUnprepareHeader(self.handle, header, size);
                }
                waveInClose(self.handle);
            }
        }
    }
}

/// A WAV of samples at [`RATE`].
pub fn to_wav(samples: &[i16]) -> Vec<u8> {
    let pcm: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
    super::wav::from_pcm16(&pcm, RATE)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A microphone that plays back a script: silence, a voice, silence.
    pub struct FakeMic {
        pub samples: VecDeque<i16>,
    }

    impl Mic for FakeMic {
        fn read(&mut self, out: &mut [i16]) -> Result<usize> {
            let n = out.len().min(self.samples.len());
            for (slot, s) in out.iter_mut().zip(self.samples.drain(..n)) {
                *slot = s;
            }
            Ok(n)
        }
    }

    /// `ms` of a tone as loud as `amplitude`, or of near silence with `0`.
    pub fn sound(ms: u64, amplitude: i16) -> Vec<i16> {
        let n = (ms * u64::from(RATE) / 1000) as usize;
        (0..n)
            .map(|i| match amplitude {
                0 => (i % 7) as i16 - 3,
                a => {
                    if (i / 20) % 2 == 0 {
                        a
                    } else {
                        -a
                    }
                }
            })
            .collect()
    }

    pub fn script(parts: &[(u64, i16)]) -> FakeMic {
        FakeMic { samples: parts.iter().flat_map(|(ms, a)| sound(*ms, *a)).collect() }
    }

    #[test]
    fn a_turn_starts_on_a_voice_and_ends_on_a_silence() {
        let mut mic = script(&[(600, 0), (1200, 3000), (1500, 0), (500, 3000)]);
        let started = std::sync::atomic::AtomicUsize::new(0);
        let turn = listen(
            &mut mic,
            &Stop::default(),
            &|| false,
            &|| {
                started.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            },
            false,
        )
        .unwrap();
        let Turn::Said(said) = turn else { panic!("a turn was heard") };
        let ms = said.len() as u64 * 1000 / u64::from(RATE);
        assert!((1200..=2500).contains(&ms), "the voice and its tail, {ms} ms");
        assert_eq!(started.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(
            mic.samples.len(),
            (1100 * RATE / 1000) as usize,
            "it stopped 900 ms into the silence"
        );
    }

    #[test]
    fn a_click_is_not_a_turn_and_silence_alone_says_nothing() {
        let mut vad = Vad::default();
        let click = sound(60, 8000);
        let quiet = sound(30, 0);
        let mut heard = Vec::new();
        for frame in click.chunks(FRAME).chain(std::iter::repeat_n(quiet.as_slice(), 50)) {
            heard.push(vad.frame(frame, false));
        }
        assert!(heard.iter().all(|h| *h == Heard::Nothing), "{heard:?}");
        let mut mic = script(&[(2000, 0)]);
        let turn = listen(&mut mic, &Stop::default(), &|| false, &|| {}, false).unwrap();
        assert_eq!(turn, Turn::Stopped, "the microphone ran out with nothing said");
    }

    #[test]
    fn while_hangar_speaks_only_a_louder_voice_interrupts() {
        let echo = sound(300, 400);
        let mut vad = Vad::default();
        let started = echo.chunks(FRAME).any(|frame| vad.frame(frame, true) == Heard::Started);
        assert!(!started, "its own voice in the microphone does not interrupt");
        let mut vad = Vad::default();
        let started = echo.chunks(FRAME).any(|frame| vad.frame(frame, false) == Heard::Started);
        assert!(started, "the same level is a voice when Hangar is quiet");
    }

    #[test]
    fn push_to_talk_keeps_everything_until_released() {
        let stop = std::sync::Arc::new(Stop::default());
        let mut mic = script(&[(300, 0), (300, 3000), (2000, 0)]);
        let turn = listen(&mut mic, &stop, &|| false, &|| {}, true).unwrap();
        let Turn::Said(said) = turn else { panic!("held turns end with the microphone") };
        assert_eq!(said.len() / FRAME, 2600 * RATE as usize / 1000 / FRAME, "silence kept too");
        let wav = to_wav(&said);
        assert_eq!(&wav[..4], b"RIFF");
    }
}
