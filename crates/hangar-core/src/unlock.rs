//! The phone's lock: Face ID, a fingerprint or the phone's own code, asked by the browser
//! (WebAuthn) and checked here, so a phone that is already unlocked in somebody else's hands
//! still cannot use Hangar.
//!
//! The phone makes a key pair that never leaves it and hands over the public half. To open, it
//! signs a challenge of ours, which it only does after recognising him. A right signature gets
//! a grant, a random word the phone sends with every request until it expires.

use crate::config::LockRecord;
use crate::pairing::{same, token_hash};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use p256::ecdsa::signature::Verifier;
use p256::ecdsa::{Signature, VerifyingKey};
use serde_json::Value;
use sha2::{Digest, Sha256};

/// How long the phone has to answer a challenge.
const CHALLENGE_MS: u64 = 2 * 60 * 1_000;

/// How long a grant lasts at most. The app drops it before, when it is put away.
pub const GRANT_MS: u64 = 12 * 60 * 60 * 1_000;

/// The most challenges and grants kept for one phone: a few open pages.
const MAX_HELD: usize = 8;

struct Held {
    device: String,
    /// The challenge itself, or a grant's hash.
    word: String,
    until: u64,
}

/// What the server remembers of the locks. Only in memory: a restart asks for Face ID again.
#[derive(Default)]
pub struct Unlocks {
    challenges: Vec<Held>,
    grants: Vec<Held>,
}

fn hold(list: &mut Vec<Held>, new: Held, now: u64) {
    list.retain(|held| held.until > now);
    let mine = list.iter().filter(|held| held.device == new.device).count();
    if mine >= MAX_HELD
        && let Some(oldest) = list.iter().position(|held| held.device == new.device)
    {
        list.remove(oldest);
    }
    list.push(new);
}

fn random_word() -> Option<String> {
    let mut bytes = [0u8; 32];
    crate::platform::random(&mut bytes).then(|| URL_SAFE_NO_PAD.encode(bytes))
}

impl Unlocks {
    /// A new challenge for `device`, or none when the system gives no randomness.
    pub fn challenge(&mut self, device: &str, now: u64) -> Option<String> {
        let word = random_word()?;
        let held = Held { device: device.into(), word: word.clone(), until: now + CHALLENGE_MS };
        hold(&mut self.challenges, held, now);
        Some(word)
    }

    /// Whether `word` is a challenge of `device` still waiting. It serves once.
    pub fn answered(&mut self, device: &str, word: &str, now: u64) -> bool {
        let found = self
            .challenges
            .iter()
            .position(|held| held.device == device && held.until > now && same(&held.word, word));
        found.map(|at| self.challenges.remove(at)).is_some()
    }

    /// Opens Hangar for `device`: the word it sends from now on.
    pub fn grant(&mut self, device: &str, now: u64) -> Option<String> {
        let word = random_word()?;
        let held = Held { device: device.into(), word: token_hash(&word), until: now + GRANT_MS };
        hold(&mut self.grants, held, now);
        Some(word)
    }

    pub fn is_open(&self, device: &str, offered: &str, now: u64) -> bool {
        let hash = token_hash(offered);
        self.grants
            .iter()
            .any(|held| held.device == device && held.until > now && same(&held.word, &hash))
    }

    /// Closes it on every page of `device`.
    pub fn close(&mut self, device: &str) {
        self.grants.retain(|held| held.device != device);
        self.challenges.retain(|held| held.device != device);
    }
}

/// What the browser hands over, each field in base64url as WebAuthn names it.
#[derive(Default)]
pub struct Answer<'a> {
    pub credential: &'a str,
    pub client_data: &'a str,
    pub auth_data: &'a str,
    /// Empty when the key is being made.
    pub signature: &'a str,
}

/// The flags of the authenticator's data: somebody touched it, it recognised who, and it
/// carries a new key.
const PRESENT: u8 = 0x01;
const RECOGNISED: u8 = 0x04;
const HAS_KEY: u8 = 0x40;

/// An ES256 public key as authenticators write it (COSE): fixed bytes around x and y.
const KEY_START: &[u8] = &[0xa5, 0x01, 0x02, 0x03, 0x26, 0x20, 0x01, 0x21, 0x58, 0x20];
const KEY_MIDDLE: &[u8] = &[0x22, 0x58, 0x20];

fn decode(text: &str) -> Option<Vec<u8>> {
    URL_SAFE_NO_PAD.decode(text.trim_end_matches('=')).ok()
}

/// The host of an origin, which is the name the key is tied to.
fn host(origin: &str) -> &str {
    let rest = origin.split_once("://").map_or(origin, |(_, rest)| rest);
    rest.split([':', '/']).next().unwrap_or_default()
}

/// The browser's half: `(challenge, origin)` when it is about `kind`.
fn client_said(client_data: &[u8], kind: &str) -> Option<(String, String)> {
    let said: Value = serde_json::from_slice(client_data).ok()?;
    if said["type"].as_str() != Some(kind) || said["crossOrigin"].as_bool() == Some(true) {
        return None;
    }
    let text = |name: &str| said[name].as_str().map(|s| s.trim_end_matches('=').to_string());
    Some((text("challenge")?, text("origin")?))
}

/// Whether the authenticator worked for `origin` and recognised him.
fn recognised(auth_data: &[u8], origin: &str) -> bool {
    let wanted = PRESENT | RECOGNISED;
    auth_data.len() >= 37
        && auth_data[..32] == Sha256::digest(host(origin).as_bytes())[..]
        && auth_data[32] & wanted == wanted
}

/// The credential's id and its key, as an uncompressed point, from the data of a new one.
fn new_key(auth_data: &[u8]) -> Option<(&[u8], Vec<u8>)> {
    if auth_data.get(32)? & HAS_KEY == 0 {
        return None;
    }
    let length = usize::from(u16::from_be_bytes([*auth_data.get(53)?, *auth_data.get(54)?]));
    let id = auth_data.get(55..55 + length)?;
    let key = auth_data.get(55 + length..)?.strip_prefix(KEY_START)?;
    let (x, rest) = key.split_at_checked(32)?;
    let y = rest.strip_prefix(KEY_MIDDLE)?.get(..32)?;
    let point = [&[0x04], x, y].concat();
    VerifyingKey::from_sec1_bytes(&point).ok()?;
    Some((id, point))
}

/// The lock of a key the phone just made, and the challenge it answered, which the caller
/// checks. `page` is the origin the request came from.
pub fn made(answer: &Answer, page: &str) -> Option<(LockRecord, String)> {
    let (challenge, origin) = client_said(&decode(answer.client_data)?, "webauthn.create")?;
    let auth_data = decode(answer.auth_data)?;
    if origin != page || !recognised(&auth_data, &origin) {
        return None;
    }
    let (id, point) = new_key(&auth_data)?;
    if decode(answer.credential)? != id {
        return None;
    }
    let record = LockRecord {
        credential: answer.credential.into(),
        key: URL_SAFE_NO_PAD.encode(point),
        origin,
    };
    Some((record, challenge))
}

/// The challenge a right signature of `lock`'s key answers.
pub fn signed(lock: &LockRecord, answer: &Answer) -> Option<String> {
    if answer.credential != lock.credential {
        return None;
    }
    let client_data = decode(answer.client_data)?;
    let (challenge, origin) = client_said(&client_data, "webauthn.get")?;
    let mut auth_data = decode(answer.auth_data)?;
    if origin != lock.origin || !recognised(&auth_data, &origin) {
        return None;
    }
    let key = VerifyingKey::from_sec1_bytes(&decode(&lock.key)?).ok()?;
    let signature = Signature::from_der(&decode(answer.signature)?).ok()?;
    auth_data.extend(Sha256::digest(&client_data));
    key.verify(&auth_data, &signature).ok()?;
    Some(challenge)
}

/// A phone that answers as a real one does, for the tests here and of the server.
#[cfg(test)]
pub mod phone {
    use super::*;
    use p256::ecdsa::SigningKey;
    use p256::ecdsa::signature::Signer;
    use serde_json::json;

    pub const ORIGIN: &str = "https://pc.tail1.ts.net";

    pub struct Phone {
        pub key: SigningKey,
        pub flags: u8,
        pub origin: &'static str,
    }

    impl Default for Phone {
        fn default() -> Phone {
            let key = SigningKey::from_slice(&[7; 32]).unwrap();
            Phone { key, flags: PRESENT | RECOGNISED, origin: ORIGIN }
        }
    }

    impl Phone {
        fn client_data(&self, kind: &str, challenge: &str) -> Vec<u8> {
            json!({"type": kind, "challenge": challenge, "origin": self.origin, "crossOrigin": false})
                .to_string()
                .into_bytes()
        }

        fn head(&self, flags: u8) -> Vec<u8> {
            let mut data = Sha256::digest(host(self.origin).as_bytes()).to_vec();
            data.push(flags);
            data.extend([0; 4]);
            data
        }

        /// The body of the request that turns the lock on.
        pub fn make(&self, challenge: &str) -> Value {
            let mut data = self.head(self.flags | HAS_KEY);
            data.extend([0; 16]);
            data.extend([0, 4]);
            data.extend(b"cred");
            let point = self.key.verifying_key().to_encoded_point(false);
            data.extend(KEY_START);
            data.extend(point.x().unwrap());
            data.extend(KEY_MIDDLE);
            data.extend(point.y().unwrap());
            json!({
                "do": "on",
                "credential": URL_SAFE_NO_PAD.encode("cred"),
                "clientData": URL_SAFE_NO_PAD.encode(self.client_data("webauthn.create", challenge)),
                "authData": URL_SAFE_NO_PAD.encode(data),
            })
        }

        /// The body of the request that opens it.
        pub fn sign(&self, challenge: &str) -> Value {
            let client = self.client_data("webauthn.get", challenge);
            let data = self.head(self.flags);
            let signature: Signature =
                self.key.sign(&[&data[..], &Sha256::digest(&client)[..]].concat());
            json!({
                "do": "open",
                "credential": URL_SAFE_NO_PAD.encode("cred"),
                "clientData": URL_SAFE_NO_PAD.encode(client),
                "authData": URL_SAFE_NO_PAD.encode(data),
                "signature": URL_SAFE_NO_PAD.encode(signature.to_der()),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::phone::{ORIGIN, Phone};
    use super::*;

    fn answer(body: &Value) -> Answer<'_> {
        let text = |name: &str| body[name].as_str().unwrap_or_default();
        Answer {
            credential: text("credential"),
            client_data: text("clientData"),
            auth_data: text("authData"),
            signature: text("signature"),
        }
    }

    /// What Chromium's own virtual authenticator answered to the challenge `challenge`, so the
    /// layout checked here is a browser's and not only the one [`Phone`] writes.
    const MADE: Answer = Answer {
        credential: "PO6iVduCTEFR3ZMVzoPg6czigw5dzcmYIvXWDvxSxr8",
        client_data: "eyJ0eXBlIjoid2ViYXV0aG4uY3JlYXRlIiwiY2hhbGxlbmdlIjoiWTJoaGJHeGxibWRsIiwib3JpZ2luIjoiaHR0cDovL2xvY2FsaG9zdDo0NDk1IiwiY3Jvc3NPcmlnaW4iOmZhbHNlfQ",
        auth_data: "SZYN5YgOjGh0NBcPZHZgW4_krrmihjLHmVzzuoMdl2NFAAAAAQECAwQFBgcIAQIDBAUGBwgAIDzuolXbgkxBUd2TFc6D4OnM4oMOXc3JmCL11g78Usa_pQECAyYgASFYIAfV-9Gw9jfTSJXBaz3SsQ0hlXOzcaOIjp-xh9VyQEwGIlggaYL_CFpCFaFEoOHEfXuFJ9sAoa4xZA9k__RYTv6qEgo",
        signature: "",
    };
    const SIGNED: Answer = Answer {
        credential: "PO6iVduCTEFR3ZMVzoPg6czigw5dzcmYIvXWDvxSxr8",
        client_data: "eyJ0eXBlIjoid2ViYXV0aG4uZ2V0IiwiY2hhbGxlbmdlIjoiWTJoaGJHeGxibWRsIiwib3JpZ2luIjoiaHR0cDovL2xvY2FsaG9zdDo0NDk1IiwiY3Jvc3NPcmlnaW4iOmZhbHNlfQ",
        auth_data: "SZYN5YgOjGh0NBcPZHZgW4_krrmihjLHmVzzuoMdl2MFAAAAAg",
        signature: "MEUCIElNweNLL1ofoqGWYPK1XFsi5MMBt0EhUY4C94A-OpsUAiEA6se5jKhb1UP_BCcgnuUaTZI3S0HSsPTGqV0DeLafw3M",
    };

    #[test]
    fn a_real_browser_makes_a_key_and_signs_with_it() {
        let (lock, word) = made(&MADE, "http://localhost:4495").unwrap();
        assert_eq!(decode(&word).unwrap(), b"challenge");
        assert_eq!(signed(&lock, &SIGNED).as_deref(), Some(word.as_str()));
        assert!(made(&MADE, "http://localhost").is_none());
        let swapped = Answer { auth_data: MADE.auth_data, ..SIGNED };
        assert!(signed(&lock, &swapped).is_none());
    }

    #[test]
    fn a_phone_makes_its_key_and_opens_with_it() {
        let phone = Phone::default();
        let body = phone.make("one");
        let (lock, challenge) = made(&answer(&body), ORIGIN).expect("a good key");
        assert_eq!((challenge.as_str(), lock.origin.as_str()), ("one", ORIGIN));
        assert_eq!(signed(&lock, &answer(&phone.sign("two"))).as_deref(), Some("two"));
    }

    #[test]
    fn a_key_is_not_taken_from_another_page_or_without_recognising_him() {
        let body = Phone::default().make("one");
        assert!(made(&answer(&body), "https://elsewhere.example").is_none());
        let touched = Phone { flags: PRESENT, ..Phone::default() };
        assert!(made(&answer(&touched.make("one")), ORIGIN).is_none());
        // A signature is not a new key.
        assert!(made(&answer(&Phone::default().sign("one")), ORIGIN).is_none());
    }

    #[test]
    fn a_wrong_signature_opens_nothing() {
        let phone = Phone::default();
        let (lock, _) = made(&answer(&phone.make("one")), ORIGIN).unwrap();
        let good = phone.sign("two");
        let other = phone.sign("three");
        let changed = |name: &str, value: &Value| {
            let mut body = good.clone();
            body[name] = value.clone();
            signed(&lock, &answer(&body)).is_none()
        };
        assert!(changed("signature", &other["signature"]));
        assert!(changed("clientData", &other["clientData"]));
        assert!(changed("credential", &Value::from("b3RoZXI")));
        assert!(changed("signature", &Value::from("")));
        let elsewhere = Phone { origin: "https://pc.tail2.ts.net", ..Phone::default() };
        assert!(signed(&lock, &answer(&elsewhere.sign("two"))).is_none());
        let touched = Phone { flags: PRESENT, ..Phone::default() };
        assert!(signed(&lock, &answer(&touched.sign("two"))).is_none());
    }

    #[test]
    fn a_challenge_serves_once_for_its_phone_and_expires() {
        let mut held = Unlocks::default();
        let word = held.challenge("d1", 0).unwrap();
        assert!(!held.answered("d2", &word, 1));
        assert!(held.answered("d1", &word, 1));
        assert!(!held.answered("d1", &word, 1));
        let late = held.challenge("d1", 0).unwrap();
        assert!(!held.answered("d1", &late, CHALLENGE_MS));
    }

    #[test]
    fn a_grant_opens_its_phone_until_it_expires_or_is_closed() {
        let mut held = Unlocks::default();
        let word = held.grant("d1", 0).unwrap();
        assert!(held.is_open("d1", &word, 1));
        assert!(!held.is_open("d2", &word, 1));
        assert!(!held.is_open("d1", "", 1));
        assert!(!held.is_open("d1", &word, GRANT_MS));
        held.close("d1");
        assert!(!held.is_open("d1", &word, 1));
        for _ in 0..20 {
            held.grant("d1", 0);
        }
        assert_eq!(held.grants.len(), MAX_HELD);
    }
}
