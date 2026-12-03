//! The little of WAV Hangar needs: wrapping raw PCM in a header, and reading how long a file
//! plays.

/// `pcm`, 16-bit little-endian mono samples at `rate`, as a WAV file.
pub fn from_pcm16(pcm: &[u8], rate: u32) -> Vec<u8> {
    let data = u32::try_from(pcm.len()).unwrap_or(u32::MAX);
    let mut out = Vec::with_capacity(pcm.len() + 44);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&data.saturating_add(36).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    out.extend_from_slice(&pcm[..data as usize]);
    out
}

/// Raw PCM out of what a speech API returned: some answer with a WAV even when asked for
/// raw samples, so a RIFF header is taken off.
pub fn strip_header(audio: &[u8]) -> &[u8] {
    match audio.starts_with(b"RIFF") {
        true => data_chunk(audio).map_or(&audio[audio.len().min(44)..], |(at, len)| {
            &audio[at..(at + len).min(audio.len())]
        }),
        false => audio,
    }
}

/// Where the `data` chunk of a WAV starts and how long it is.
fn data_chunk(wav: &[u8]) -> Option<(usize, usize)> {
    let mut at = 12;
    while at + 8 <= wav.len() {
        let len = u32::from_le_bytes(wav[at + 4..at + 8].try_into().ok()?) as usize;
        if &wav[at..at + 4] == b"data" {
            return Some((at + 8, len));
        }
        at = at.checked_add(8 + len + (len & 1))?;
    }
    None
}

/// How long a WAV plays, in milliseconds, from its `fmt ` byte rate and its `data` length.
pub fn duration_ms(wav: &[u8]) -> Option<u64> {
    if !wav.starts_with(b"RIFF") || wav.get(8..12) != Some(b"WAVE") {
        return None;
    }
    let fmt = wav.windows(4).position(|w| w == b"fmt ")?;
    let rate = u32::from_le_bytes(wav.get(fmt + 16..fmt + 20)?.try_into().ok()?);
    let (at, len) = data_chunk(wav)?;
    let len = len.min(wav.len().saturating_sub(at));
    (rate > 0).then(|| len as u64 * 1000 / u64::from(rate))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pcm_wrapped_as_wav_reads_back_its_length() {
        let pcm = vec![0u8; 48_000]; // one second at 24 kHz, 16 bit
        let wav = from_pcm16(&pcm, 24_000);
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(wav.len(), 48_044);
        assert_eq!(duration_ms(&wav), Some(1_000));
        assert_eq!(strip_header(&wav), &pcm[..]);
        assert_eq!(strip_header(b"rawpcm"), b"rawpcm");
        assert_eq!(duration_ms(b"not a wav"), None);
    }
}
