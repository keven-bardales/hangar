//! Pairing a phone with a short code instead of a shared token (`docs/phone.md`).
//!
//! The window or `hangar phone pair` asks for a code and shows it as a QR. The phone sends it
//! back once to `POST /api/pair` and gets a token of its own, which is kept in `config.json`
//! only as its SHA-256. A code is eight characters with no `0`, `O`, `1` or `I`, works once,
//! lasts ten minutes, and the server takes at most five wrong codes a minute, so guessing one
//! (32^8 codes) is out of reach.

use crate::config::DeviceRecord;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The characters a code is made of: base32 without the ones a person misreads.
pub const ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

/// How many characters a code has.
pub const CODE_LEN: usize = 8;

/// How long a code works after it is made.
pub const CODE_TTL_MS: u64 = 10 * 60_000;

/// How many wrong codes the server takes in a minute before it answers 429.
pub const MAX_WRONG_PER_MINUTE: usize = 5;

/// How long a used or expired code is remembered, so trying it again says 410 and not 401.
const REMEMBER_MS: u64 = 60 * 60_000;

/// The most codes kept at once; a new one pushes the oldest out.
const MAX_CODES: usize = 8;

/// How often a device's `last_seen` is written, at most.
pub const SEEN_EVERY_MS: u64 = 60_000;

/// One code, as the window and the CLI show it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Code {
    pub code: String,
    pub created_ms: u64,
    pub expires_ms: u64,
    /// The phone that used it, once one did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paired: Option<Paired>,
}

/// The device a code paired.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Paired {
    pub device: String,
    pub name: String,
}

/// Why a code was not accepted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// No such code: 401.
    Wrong,
    /// It was used already, or it expired: 410.
    Gone,
    /// Too many wrong codes in the last minute: 429.
    TooMany,
}

/// The codes the server knows and the wrong tries of the last minute.
#[derive(Debug, Default)]
pub struct Pairing {
    codes: Vec<Code>,
    wrong: Vec<u64>,
}

impl Pairing {
    /// A new code, valid for ten minutes from `now_ms`. `None` when the system gave no
    /// randomness, which leaves pairing off rather than guessable.
    pub fn start(&mut self, now_ms: u64) -> Option<Code> {
        self.start_with(now_ms, crate::platform::random)
    }

    fn start_with(&mut self, now_ms: u64, random: impl FnOnce(&mut [u8]) -> bool) -> Option<Code> {
        self.forget(now_ms);
        let code = Code {
            code: code_from(random)?,
            created_ms: now_ms,
            expires_ms: now_ms + CODE_TTL_MS,
            paired: None,
        };
        if self.codes.len() >= MAX_CODES {
            self.codes.remove(0);
        }
        self.codes.push(code.clone());
        Some(code)
    }

    /// The codes still remembered, oldest first.
    pub fn codes(&mut self, now_ms: u64) -> Vec<Code> {
        self.forget(now_ms);
        self.codes.clone()
    }

    /// Takes `offered` for `device`: the code is used up and records who used it.
    ///
    /// Every known code is compared, each in a time that does not depend on where it differs,
    /// so the timing of the answer says nothing about how close a guess was.
    pub fn redeem(&mut self, offered: &str, now_ms: u64, device: Paired) -> Result<(), Refused> {
        self.forget(now_ms);
        self.wrong.retain(|at| now_ms.saturating_sub(*at) < 60_000);
        if self.wrong.len() >= MAX_WRONG_PER_MINUTE {
            return Err(Refused::TooMany);
        }
        let offered = normalize(offered);
        let mut found = None;
        for (at, code) in self.codes.iter().enumerate() {
            if same(&offered, &code.code) {
                found = Some(at);
            }
        }
        let Some(at) = found else {
            self.wrong.push(now_ms);
            return Err(Refused::Wrong);
        };
        let code = &mut self.codes[at];
        if code.paired.is_some() || now_ms >= code.expires_ms {
            return Err(Refused::Gone);
        }
        code.paired = Some(device);
        Ok(())
    }

    fn forget(&mut self, now_ms: u64) {
        self.codes.retain(|code| now_ms < code.expires_ms + REMEMBER_MS);
    }
}

/// Where a pairing link points: the Tailscale address when it publishes `port`, or this
/// machine's own, which a phone reaches only through Tailscale.
pub fn base(tailscale: &crate::tailscale::Status, port: u16) -> String {
    match (&tailscale.url, tailscale.published) {
        (Some(url), true) => url.trim_end_matches('/').to_string(),
        _ => format!("http://127.0.0.1:{port}"),
    }
}

/// The link a QR carries: the app reads the code from the fragment, which never reaches a
/// server log.
pub fn link(base: &str, code: &str) -> String {
    format!("{base}/#pair={code}")
}

/// A code as a person may type it: any case, with spaces or a dash in the middle.
pub fn normalize(code: &str) -> String {
    code.chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

fn code_from(random: impl FnOnce(&mut [u8]) -> bool) -> Option<String> {
    let mut bytes = [0u8; CODE_LEN];
    if !random(&mut bytes) {
        return None;
    }
    // 256 is a multiple of 32, so taking five bits favours no character.
    Some(bytes.iter().map(|byte| ALPHABET[usize::from(byte & 31)] as char).collect())
}

/// Whether two strings are equal, in a time that depends only on the second one's length.
/// An empty `expected` matches nothing.
pub fn same(offered: &str, expected: &str) -> bool {
    let (a, b) = (offered.as_bytes(), expected.as_bytes());
    let mut diff = u8::from(a.len() != b.len() || b.is_empty());
    for (at, byte) in b.iter().enumerate() {
        diff |= byte ^ a.get(at).copied().unwrap_or(0);
    }
    diff == 0
}

/// The SHA-256 of a token as lowercase hex, which is all the config keeps of a device's token.
pub fn token_hash(token: &str) -> String {
    Sha256::digest(token.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The device whose token is `offered`, compared against every device without stopping early.
pub fn device_of<'a>(devices: &'a [DeviceRecord], offered: &str) -> Option<&'a DeviceRecord> {
    if offered.is_empty() {
        return None;
    }
    let hash = token_hash(offered);
    let mut found = None;
    for device in devices {
        if same(&hash, &device.token_sha256) {
            found = Some(device);
        }
    }
    found
}

/// A new device id: `d` and twelve hex characters.
pub fn new_device_id() -> Option<String> {
    let mut bytes = [0u8; 6];
    crate::platform::random(&mut bytes)
        .then(|| format!("d{}", bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()))
}

/// A device name as the phone sent it, cut to something a list can show.
pub fn clean_name(name: &str) -> String {
    let name: String = name.chars().filter(|c| !c.is_control()).collect();
    let name = name.trim();
    match name.is_empty() {
        true => "Teléfono".into(),
        false => name.chars().take(60).collect(),
    }
}

/// A QR code as a square of modules, `true` for dark.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Qr {
    pub width: usize,
    pub dark: Vec<bool>,
}

impl Qr {
    /// The QR of `text`, or `None` when it is too long for one.
    pub fn of(text: &str) -> Option<Qr> {
        let code = qrcode::QrCode::with_error_correction_level(text.as_bytes(), qrcode::EcLevel::M)
            .ok()?;
        let width = code.width();
        let dark = code.to_colors().into_iter().map(|c| c == qrcode::Color::Dark).collect();
        Some(Qr { width, dark })
    }

    /// Whether the module at `x`, `y` is dark; outside the square is the light margin.
    pub fn at(&self, x: isize, y: isize) -> bool {
        if x < 0 || y < 0 || x as usize >= self.width || y as usize >= self.width {
            return false;
        }
        self.dark[y as usize * self.width + x as usize]
    }

    /// The code for a terminal: two rows of modules per line with half blocks, black on white
    /// whatever the terminal's own colours, with a light margin of two modules.
    pub fn terminal(&self) -> String {
        const MARGIN: isize = 2;
        let side = self.width as isize;
        let mut out = String::new();
        let mut y = -MARGIN;
        while y < side + MARGIN {
            let mut last = None;
            for x in -MARGIN..side + MARGIN {
                let (top, bottom) = (self.at(x, y), self.at(x, y + 1));
                let colours = (top, bottom);
                if last != Some(colours) {
                    let fg = if top { 30 } else { 97 };
                    let bg = if bottom { 40 } else { 107 };
                    out.push_str(&format!("\x1b[{fg};{bg}m"));
                    last = Some(colours);
                }
                out.push('▀');
            }
            out.push_str("\x1b[0m\n");
            y += 2;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(name: &str) -> Paired {
        Paired { device: "d1".into(), name: name.into() }
    }

    fn fixed(byte: u8) -> impl FnOnce(&mut [u8]) -> bool {
        move |bytes: &mut [u8]| {
            bytes.fill(byte);
            true
        }
    }

    #[test]
    fn a_code_is_eight_unambiguous_characters() {
        for _ in 0..50 {
            let code = Pairing::default().start(0).unwrap().code;
            assert_eq!(code.len(), CODE_LEN);
            assert!(code.bytes().all(|b| ALPHABET.contains(&b)), "{code}");
            assert!(!code.contains(['0', 'O', '1', 'I']), "{code}");
        }
        assert!(Pairing::default().start_with(0, |_| false).is_none(), "no randomness, no code");
    }

    #[test]
    fn a_code_works_once_and_then_is_gone() {
        let mut pairing = Pairing::default();
        let code = pairing.start_with(1_000, fixed(3)).unwrap().code;
        assert_eq!(pairing.redeem(&code.to_lowercase(), 2_000, device("a")), Ok(()));
        assert_eq!(pairing.redeem(&code, 3_000, device("b")), Err(Refused::Gone));
        let codes = pairing.codes(3_000);
        assert_eq!(codes[0].paired.as_ref().unwrap().name, "a");
    }

    #[test]
    fn a_code_expires_after_ten_minutes() {
        let mut pairing = Pairing::default();
        let code = pairing.start_with(0, fixed(4)).unwrap().code;
        assert_eq!(pairing.redeem(&code, CODE_TTL_MS, device("a")), Err(Refused::Gone));
        // Long after, it is forgotten and reads as wrong.
        let later = CODE_TTL_MS + REMEMBER_MS + 1;
        assert_eq!(pairing.redeem(&code, later, device("a")), Err(Refused::Wrong));
    }

    #[test]
    fn five_wrong_codes_in_a_minute_stop_even_the_right_one() {
        let mut pairing = Pairing::default();
        let code = pairing.start_with(0, fixed(5)).unwrap().code;
        for at in 0..5 {
            assert_eq!(pairing.redeem("ABCDEFGH", at * 1_000, device("x")), Err(Refused::Wrong));
        }
        assert_eq!(pairing.redeem(&code, 6_000, device("x")), Err(Refused::TooMany));
        // A minute after the first wrong one, a try is allowed again.
        assert_eq!(pairing.redeem(&code, 60_001, device("x")), Ok(()));
    }

    #[test]
    fn a_device_is_found_by_its_token_hash_only() {
        let devices = vec![DeviceRecord {
            id: "d1".into(),
            name: "Pixel".into(),
            token_sha256: token_hash("abc"),
            created: 1,
            last_seen: 1,
            lock: None,
        }];
        assert_eq!(device_of(&devices, "abc").map(|d| d.id.as_str()), Some("d1"));
        assert!(device_of(&devices, "abd").is_none());
        assert!(device_of(&devices, "").is_none());
        assert_eq!(token_hash("abc").len(), 64);
        assert_ne!(devices[0].token_sha256, "abc", "the token itself is not kept");
    }

    #[test]
    fn a_device_name_is_cleaned() {
        assert_eq!(clean_name("  "), "Teléfono");
        assert_eq!(clean_name("Pixel\n8"), "Pixel8");
        assert_eq!(clean_name(&"x".repeat(200)).len(), 60);
    }

    #[test]
    fn a_qr_is_drawn_with_half_blocks_and_a_margin() {
        let qr = Qr::of("https://example.ts.net/#pair=ABCDEFGH").unwrap();
        assert!(qr.width >= 21);
        let text = qr.terminal();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), (qr.width + 4).div_ceil(2));
        assert!(
            lines.iter().all(|line| line.chars().filter(|c| *c == '▀').count() == qr.width + 4)
        );
        // The finder pattern's corner is dark.
        assert!(qr.at(0, 0) && !qr.at(-1, 0));
    }
}
