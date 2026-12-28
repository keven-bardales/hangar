//! Asks for the user's eyes when a session needs them. Only on Windows for now: Hangar's own
//! chime, and a taskbar button that lights up until the window is brought forward.

#[cfg(any(windows, test))]
use std::sync::OnceLock;

/// Samples per second of the chime.
#[cfg(any(windows, test))]
const RATE: u32 = 22_050;
/// The chime's two notes in hertz, rising, so it differs from the system's single beeps.
#[cfg(any(windows, test))]
const NOTES: [f32; 2] = [987.77, 1318.51];
/// How long each note lasts, in milliseconds.
#[cfg(any(windows, test))]
const NOTE_MS: u32 = 140;
/// Peak loudness, out of 1, kept low so the chime never startles.
#[cfg(any(windows, test))]
const LOUDNESS: f32 = 0.32;

/// Hangar's chime as a WAV file: two short notes that fade out.
#[cfg(any(windows, test))]
pub fn chime() -> &'static [u8] {
    static WAV: OnceLock<Vec<u8>> = OnceLock::new();
    WAV.get_or_init(|| {
        let per_note = (RATE * NOTE_MS / 1000) as usize;
        let mut samples: Vec<i16> = Vec::with_capacity(per_note * NOTES.len());
        for note in NOTES {
            for i in 0..per_note {
                let t = i as f32 / RATE as f32;
                let fade = (-t * 18.0).exp();
                // A short rise at the start avoids a click.
                let rise = (i as f32 / 60.0).min(1.0);
                let wave = (std::f32::consts::TAU * note * t).sin()
                    + 0.25 * (std::f32::consts::TAU * note * 2.0 * t).sin();
                samples.push((wave / 1.25 * fade * rise * LOUDNESS * i16::MAX as f32) as i16);
            }
        }
        wav(&samples)
    })
}

/// A mono 16-bit PCM WAV file holding `samples`.
#[cfg(any(windows, test))]
fn wav(samples: &[i16]) -> Vec<u8> {
    let data = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for sample in samples {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    out
}

/// Plays the chime without waiting for it to end.
#[cfg(windows)]
pub fn play() {
    use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
    let sound = chime();
    // SAFETY: `sound` is a whole WAV file in static memory, so it outlives the asynchronous
    // playback.
    unsafe {
        PlaySoundW(
            sound.as_ptr() as *const u16,
            std::ptr::null_mut(),
            SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
        )
    };
}

#[cfg(not(windows))]
pub fn play() {}

/// Lights this window's taskbar button until the user brings the window forward; does
/// nothing while the window is already in front.
#[cfg(windows)]
pub fn flash() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FLASHW_TIMERNOFG, FLASHW_TRAY, FLASHWINFO, FlashWindowEx, GetForegroundWindow,
    };
    let Some(window) = crate::instance::own_window() else { return };
    // SAFETY: a plain query with no arguments.
    if unsafe { GetForegroundWindow() } == window {
        return;
    }
    let info = FLASHWINFO {
        cbSize: std::mem::size_of::<FLASHWINFO>() as u32,
        hwnd: window,
        dwFlags: FLASHW_TRAY | FLASHW_TIMERNOFG,
        uCount: 3,
        dwTimeout: 0,
    };
    // SAFETY: `info` is filled in and lives for the call.
    unsafe { FlashWindowEx(&info) };
}

#[cfg(not(windows))]
pub fn flash() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chime_is_a_whole_wav_file_of_two_notes() {
        let wav = chime();
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..16], b"WAVEfmt ");
        assert_eq!(u32::from_le_bytes(wav[4..8].try_into().unwrap()) as usize, wav.len() - 8);
        let data = u32::from_le_bytes(wav[40..44].try_into().unwrap()) as usize;
        assert_eq!(data, wav.len() - 44);
        assert_eq!(data, 2 * 2 * (RATE * NOTE_MS / 1000) as usize, "two notes of 16-bit samples");
        let loudest = wav[44..]
            .chunks(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs())
            .max()
            .unwrap();
        assert!(loudest > 1000 && loudest < i16::MAX as u16 / 2, "audible but soft: {loudest}");
    }
}
