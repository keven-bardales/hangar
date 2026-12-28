//! Web push: a notice that reaches a phone whose app is closed.
//!
//! The phone's browser hands over an address at its maker's push service and two keys. A notice
//! is encrypted for that phone (RFC 8291), so the service carries it without reading it, and is
//! signed with this Hangar's own key (VAPID, RFC 8292), so nobody else can use the address.
//!
//! What travels is the "declarative" JSON iOS 18.4 and later draw on their own; the app's
//! service worker draws the same JSON everywhere else.

use crate::config::PushRecord;
use crate::speech::http::{self, HttpError, Payload};
use crate::speech::play::Stop;
use aes_gcm::aead::Aead;
use aes_gcm::{Aes128Gcm, KeyInit, Nonce};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hkdf::Hkdf;
use p256::ecdsa::signature::Signer;
use p256::ecdsa::{Signature, SigningKey};
use p256::elliptic_curve::sec1::ToEncodedPoint;
use p256::{PublicKey, SecretKey};
use serde_json::{Value, json};
use sha2::Sha256;

/// The hosts a notice may be sent to. The address comes from the phone, and the computer must
/// not be made to call any other machine.
const HOSTS: &[&str] = &["fcm.googleapis.com", "updates.push.services.mozilla.com"];
const HOST_ENDINGS: &[&str] = &[".push.apple.com", ".notify.windows.com"];

/// How long the push service keeps a notice for a phone that is off.
const TTL_S: u64 = 12 * 60 * 60;
/// How long a signature is good for; the standard allows a day at most.
const SIGNED_FOR_S: u64 = 12 * 60 * 60;
/// Who signs. Apple refuses a subject that is not an address, and a real one would hand the
/// user's to the push service.
const SUBJECT: &str = "mailto:hangar@example.com";
/// The one record a notice is encrypted in.
const RECORD_SIZE: u32 = 4096;
/// The most characters of a notice's text, well under what one record holds.
const MAX_TEXT: usize = 400;

/// How sending a notice went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sent {
    Yes,
    /// The phone unsubscribed or the app was deleted: the address is dead for good.
    Gone,
    Failed(String),
}

fn decode(text: &str) -> Option<Vec<u8>> {
    URL_SAFE_NO_PAD.decode(text.trim_end_matches('=')).ok()
}

/// A new signing key, as the config keeps it. `None` without randomness.
pub fn new_key() -> Option<String> {
    Some(URL_SAFE_NO_PAD.encode(random_secret()?.to_bytes()))
}

fn random_secret() -> Option<SecretKey> {
    // A random number is out of the curve's range about once in 2^32.
    (0..4).find_map(|_| {
        let mut bytes = [0u8; 32];
        crate::platform::random(&mut bytes).then(|| SecretKey::from_slice(&bytes).ok()).flatten()
    })
}

/// The public half of `key`, which the browser asks for to subscribe.
pub fn public_key(key: &str) -> Option<String> {
    let secret = SecretKey::from_slice(&decode(key)?).ok()?;
    Some(URL_SAFE_NO_PAD.encode(secret.public_key().to_encoded_point(false).as_bytes()))
}

/// The `https://host` of an address, when it is one of the push services'.
fn service(endpoint: &str) -> Option<&str> {
    let rest = endpoint.strip_prefix("https://")?;
    let host = &rest[..rest.find('/')?];
    let known = HOSTS.contains(&host) || HOST_ENDINGS.iter().any(|end| host.ends_with(end));
    // `#`, `?` and `\` end a host for `curl` too, and it expands `[1-9]` and `{a,b}`.
    let name = host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'));
    let plain = name && endpoint.chars().all(|c| c.is_ascii_graphic() && !"[]{}\\#".contains(c));
    (known && plain && endpoint.len() <= 1_000).then(|| &endpoint[.."https://".len() + host.len()])
}

/// Whether a phone's subscription is one a notice can be sent to.
pub fn valid(record: &PushRecord) -> bool {
    let point = decode(&record.p256dh).and_then(|key| PublicKey::from_sec1_bytes(&key).ok());
    service(&record.endpoint).is_some()
        && point.is_some()
        && decode(&record.auth).is_some_and(|auth| auth.len() == 16)
        && valid_origin(&record.origin)
}

/// The app's own address, which a tapped notice opens: a scheme and a host, nothing else.
fn valid_origin(origin: &str) -> bool {
    let host = origin.strip_prefix("https://").or_else(|| {
        origin.strip_prefix("http://").filter(|host| {
            host.split(':').next().is_some_and(|name| {
                matches!(name, "localhost" | "127.0.0.1") || name.ends_with(".localhost")
            })
        })
    });
    host.is_some_and(|host| {
        !host.is_empty()
            && host.len() < 254
            && host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'))
    })
}

/// `plain` as the `aes128gcm` body only the phone that owns `ua` and `auth` can read.
fn encrypt(
    plain: &[u8],
    ua: &PublicKey,
    auth: &[u8],
    sender: &SecretKey,
    salt: &[u8; 16],
) -> Option<Vec<u8>> {
    let ua_point = ua.to_encoded_point(false);
    let as_point = sender.public_key().to_encoded_point(false);
    let shared = p256::ecdh::diffie_hellman(sender.to_nonzero_scalar(), ua.as_affine());

    let mut info = b"WebPush: info\0".to_vec();
    info.extend_from_slice(ua_point.as_bytes());
    info.extend_from_slice(as_point.as_bytes());
    let mut ikm = [0u8; 32];
    Hkdf::<Sha256>::new(Some(auth), shared.raw_secret_bytes()).expand(&info, &mut ikm).ok()?;

    let keys = Hkdf::<Sha256>::new(Some(salt), &ikm);
    let (mut key, mut nonce) = ([0u8; 16], [0u8; 12]);
    keys.expand(b"Content-Encoding: aes128gcm\0", &mut key).ok()?;
    keys.expand(b"Content-Encoding: nonce\0", &mut nonce).ok()?;

    // 2 marks the last record.
    let padded = [plain, &[2]].concat();
    if padded.len() + 16 > RECORD_SIZE as usize {
        return None;
    }
    let sealed = Aes128Gcm::new_from_slice(&key)
        .ok()?
        .encrypt(Nonce::from_slice(&nonce), padded.as_slice())
        .ok()?;

    let mut body = salt.to_vec();
    body.extend_from_slice(&RECORD_SIZE.to_be_bytes());
    body.push(u8::try_from(as_point.as_bytes().len()).ok()?);
    body.extend_from_slice(as_point.as_bytes());
    body.extend_from_slice(&sealed);
    Some(body)
}

/// The `Authorization` header that says this Hangar is the one the phone subscribed to.
fn authorization(key: &str, endpoint: &str, now_s: u64) -> Option<String> {
    let signing = SigningKey::from_slice(&decode(key)?).ok()?;
    let head = URL_SAFE_NO_PAD.encode(r#"{"typ":"JWT","alg":"ES256"}"#);
    let claims = json!({
        "aud": service(endpoint)?,
        "exp": now_s + SIGNED_FOR_S,
        "sub": SUBJECT,
    });
    let signed = format!("{head}.{}", URL_SAFE_NO_PAD.encode(claims.to_string()));
    let signature: Signature = signing.sign(signed.as_bytes());
    let signature = URL_SAFE_NO_PAD.encode(signature.to_bytes());
    Some(format!("vapid t={signed}.{signature}, k={}", public_key(key)?))
}

/// What a notice says and where a tap on it goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub title: String,
    pub body: String,
    /// The path in the app, such as `/session/ab12`.
    pub path: String,
    /// A newer notice with the same tag takes the place of the last one.
    pub tag: String,
    /// The number on the app's icon: how many sessions have something for him.
    pub badge: usize,
}

impl Message {
    /// The declarative JSON of the notice, with addresses under the app's own origin.
    fn json(&self, origin: &str) -> Value {
        let cut = |text: &str| text.chars().take(MAX_TEXT).collect::<String>();
        json!({
            // The number that tells WebKit to draw this without the page's code.
            "web_push": 8030,
            "notification": {
                "title": cut(&self.title),
                "body": cut(&self.body),
                "navigate": format!("{origin}{}", self.path),
                "tag": self.tag,
                "icon": format!("{origin}/icon-192.png"),
                "silent": false,
                "app_badge": self.badge.to_string(),
            },
            // The standard moved it out of `notification`; WebKit first shipped it inside.
            "app_badge": self.badge.to_string(),
        })
    }
}

/// Sends one notice to one phone. Runs `curl`, so call it off the daemon's tick.
pub fn send(key: &str, to: &PushRecord, message: &Message, now_s: u64) -> Sent {
    let mut salt = [0u8; 16];
    let body = (|| {
        let ua = PublicKey::from_sec1_bytes(&decode(&to.p256dh)?).ok()?;
        let auth = decode(&to.auth)?;
        let sender = random_secret()?;
        if !crate::platform::random(&mut salt) {
            return None;
        }
        let plain = message.json(&to.origin).to_string();
        encrypt(plain.as_bytes(), &ua, &auth, &sender, &salt)
    })();
    let (Some(body), Some(signed)) = (body, authorization(key, &to.endpoint, now_s)) else {
        return Sent::Failed("could not write the notice".into());
    };
    let ttl = TTL_S.to_string();
    let headers = [
        ("Authorization", signed.as_str()),
        ("Content-Encoding", "aes128gcm"),
        ("TTL", ttl.as_str()),
        ("Urgency", "high"),
    ];
    let scratch = crate::config::state_dir().join("push");
    match http::post(&to.endpoint, &headers, &Payload::Bytes(&body), &scratch, &Stop::default()) {
        Ok(_) => Sent::Yes,
        Err(e) => match e.downcast_ref::<HttpError>() {
            Some(HttpError { status: 404 | 410, .. }) => Sent::Gone,
            _ => Sent::Failed(format!("{e:#}")),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::ecdsa::VerifyingKey;
    use p256::ecdsa::signature::Verifier;

    fn secret(text: &str) -> SecretKey {
        SecretKey::from_slice(&decode(text).unwrap()).unwrap()
    }

    const UA_PUBLIC: &str =
        "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4";

    fn record(endpoint: &str) -> PushRecord {
        PushRecord {
            endpoint: endpoint.into(),
            p256dh: UA_PUBLIC.into(),
            auth: "BTBZMqHH6r4Tts7J_aSIgg".into(),
            origin: "https://pc.tail.ts.net".into(),
            ..PushRecord::default()
        }
    }

    /// The example of RFC 8291, section 5 and appendix A.
    #[test]
    fn a_notice_is_encrypted_as_the_standards_example() {
        let ua = PublicKey::from_sec1_bytes(&decode(UA_PUBLIC).unwrap()).unwrap();
        let salt: [u8; 16] = decode("DGv6ra1nlYgDCS1FRnbzlw").unwrap().try_into().unwrap();
        let body = encrypt(
            b"When I grow up, I want to be a watermelon",
            &ua,
            &decode("BTBZMqHH6r4Tts7J_aSIgg").unwrap(),
            &secret("yfWPiYE-n46HLnH0KqZOF1fJJU3MYrct3AELtAQ-oRw"),
            &salt,
        );
        assert_eq!(
            URL_SAFE_NO_PAD.encode(body.unwrap()),
            "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27ml\
             mlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPT\
             pK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN"
        );
    }

    #[test]
    fn the_signature_names_the_service_and_verifies_with_the_public_key() {
        let key = new_key().unwrap();
        let endpoint = "https://web.push.apple.com/QOe/abc";
        let header = authorization(&key, endpoint, 1_000).unwrap();
        let (token, public) = header.strip_prefix("vapid t=").unwrap().split_once(", k=").unwrap();
        let (signed, signature) = token.rsplit_once('.').unwrap();
        let verifying = VerifyingKey::from_sec1_bytes(&decode(public).unwrap()).unwrap();
        let signature = Signature::from_slice(&decode(signature).unwrap()).unwrap();
        verifying.verify(signed.as_bytes(), &signature).unwrap();
        let claims: Value =
            serde_json::from_slice(&decode(signed.split_once('.').unwrap().1).unwrap()).unwrap();
        assert_eq!(claims["aud"], "https://web.push.apple.com");
        assert_eq!(claims["exp"], 1_000 + SIGNED_FOR_S);
    }

    #[test]
    fn only_a_push_services_address_is_taken() {
        for good in [
            "https://web.push.apple.com/abc",
            "https://fcm.googleapis.com/fcm/send/abc",
            "https://updates.push.services.mozilla.com/wpush/v2/abc",
            "https://wns2-par02p.notify.windows.com/w/?token=abc",
        ] {
            assert!(valid(&record(good)), "{good}");
        }
        for bad in [
            "http://web.push.apple.com/abc",
            "https://127.0.0.1/abc",
            "https://web.push.apple.com.evil.test/abc",
            "https://web.push.apple.com@evil.test/abc",
            "https://web.push.apple.com:22/abc",
            "https://evilpush.apple.com/abc",
            "https://127.0.0.1:8443#.push.apple.com/abc",
            "https://127.0.0.1?.push.apple.com/abc",
            "https://127.0.0.1\\.push.apple.com/abc",
            "https://web.push.apple.com/a[1-9999]",
            "https://web.push.apple.com/{a,b}",
            "https://web.push.apple.com",
            "https://web.push.apple.com/a b",
        ] {
            assert!(!valid(&record(bad)), "{bad}");
        }
        let good = record("https://web.push.apple.com/abc");
        assert!(!valid(&PushRecord { auth: "c2hvcnQ".into(), ..good.clone() }));
        assert!(!valid(&PushRecord { p256dh: "BAAA".into(), ..good.clone() }));
        for origin in ["http://pc.test", "https://", "https://a/b", "javascript:1"] {
            assert!(!valid(&PushRecord { origin: origin.into(), ..good.clone() }), "{origin}");
        }
    }

    #[test]
    fn the_notice_opens_its_session_in_the_app() {
        let message = Message {
            title: "Te necesita: checkout".into(),
            body: "x".repeat(5_000),
            path: "/session/ab12".into(),
            tag: "ab12".into(),
            badge: 2,
        };
        let json = message.json("https://pc.tail.ts.net");
        assert_eq!(json["web_push"], 8030);
        assert_eq!(json["notification"]["navigate"], "https://pc.tail.ts.net/session/ab12");
        assert_eq!(json["app_badge"], "2");
        assert!(json.to_string().len() < 3_000, "a long text still fits in one record");
    }
}
