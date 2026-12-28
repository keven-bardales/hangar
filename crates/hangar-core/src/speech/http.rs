//! HTTPS requests through the system's `curl`, which Windows 10 and later, macOS and Linux
//! all ship, so Hangar needs no TLS stack of its own.
//!
//! Secrets never reach a command line, where any process could read them: the headers go in
//! a `curl` config read from stdin, and the body in a file only this user can read.

use super::play::Stop;
use anyhow::{Context, Result, bail};
use serde_json::Value;
use std::path::Path;

/// A header as `curl -K` reads it: inside double quotes, with `\` and `"` escaped.
fn quoted(text: &str) -> String {
    let clean: String = text.chars().filter(|c| !c.is_control()).collect();
    format!("\"{}\"", clean.replace('\\', "\\\\").replace('"', "\\\""))
}

/// What a request carries.
pub enum Payload<'a> {
    /// A JSON body, written to a scratch file first.
    Json(&'a Value),
    /// A multipart form: text fields, and one file field with its path.
    Form { fields: &'a [(&'a str, &'a str)], file: (&'a str, &'a Path) },
    /// Bytes as they are, written to a scratch file first.
    Bytes(&'a [u8]),
}

/// The config `curl` reads from stdin for one request. `body` is the file a JSON payload
/// was written to.
pub fn config(url: &str, headers: &[(&str, &str)], payload: &Payload, body: &Path) -> String {
    let mut out = format!("url = {}\n", quoted(url));
    for (name, value) in headers {
        out.push_str(&format!("header = {}\n", quoted(&format!("{name}: {value}"))));
    }
    match payload {
        Payload::Json(_) => {
            out.push_str("header = \"Content-Type: application/json\"\n");
            out.push_str(&format!("data-binary = {}\n", quoted(&format!("@{}", body.display()))));
        }
        Payload::Bytes(_) => {
            out.push_str("header = \"Content-Type: application/octet-stream\"\n");
            out.push_str(&format!("data-binary = {}\n", quoted(&format!("@{}", body.display()))));
        }
        Payload::Form { fields, file: (name, path) } => {
            for (field, value) in *fields {
                out.push_str(&format!("form-string = {}\n", quoted(&format!("{field}={value}"))));
            }
            out.push_str(&format!("form = {}\n", quoted(&format!("{name}=@{}", path.display()))));
        }
    }
    out
}

/// Marks the end of the body in `curl`'s output, followed by the status code.
const STATUS_MARK: &[u8] = b"\n#hangar-status ";

/// POSTs `payload` to `url` and returns the answer's bytes. `scratch` is a folder where a
/// JSON body waits for `curl`; the file is removed after.
pub fn post(
    url: &str,
    headers: &[(&str, &str)],
    payload: &Payload,
    scratch: &Path,
    stop: &Stop,
) -> Result<Vec<u8>> {
    std::fs::create_dir_all(scratch).context("could not make the scratch folder")?;
    let file = scratch.join(format!("body-{}-{:x}.json", crate::ids::now_ms(), fastrand()));
    let written = match payload {
        Payload::Json(body) => {
            Some(serde_json::to_vec(body).context("could not write the request")?)
        }
        Payload::Bytes(bytes) => Some(bytes.to_vec()),
        Payload::Form { .. } => None,
    };
    if let Some(bytes) = written {
        crate::config::write_atomic(&file, &bytes).context("could not write the request")?;
    }
    let mut command = crate::platform::command("curl");
    // `-q` first: a user's `.curlrc` with `verbose` or `trace` would print the key headers.
    command.args(["-q", "-sS", "--globoff", "--max-time", "170", "-K", "-", "-w"]);
    command.arg(format!("{}%{{http_code}}", String::from_utf8_lossy(STATUS_MARK)));
    let result = stop.run(&mut command, config(url, headers, payload, &file).as_bytes());
    let _ = std::fs::remove_file(&file);
    let out = result.context("could not run curl")?;
    let cut = out.stdout.windows(STATUS_MARK.len()).rposition(|w| w == STATUS_MARK);
    let (answer, status) = match cut {
        Some(at) => (&out.stdout[..at], &out.stdout[at + STATUS_MARK.len()..]),
        None => (&out.stdout[..], &b"0"[..]),
    };
    let status: u16 = String::from_utf8_lossy(status).trim().parse().unwrap_or(0);
    if !out.ok || status == 0 {
        bail!("curl failed: {}", curl_error(&out.stderr));
    }
    if !(200..300).contains(&status) {
        let json: Value = serde_json::from_slice(answer).unwrap_or(Value::Null);
        let message = ["/error/message", "/detail/message", "/detail"]
            .iter()
            .find_map(|at| json.pointer(at).and_then(Value::as_str))
            .map_or_else(
                || String::from_utf8_lossy(answer).chars().take(300).collect(),
                str::to_string,
            );
        bail!(HttpError { status, message });
    }
    Ok(answer.to_vec())
}

/// curl's error text without request or header lines, which could carry a key.
fn curl_error(stderr: &[u8]) -> String {
    String::from_utf8_lossy(stderr)
        .lines()
        .filter(|line| !line.starts_with(['>', '<', '*', '{', '}']))
        .filter(|line| !line.to_ascii_lowercase().contains("key"))
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(300)
        .collect()
}

/// [`post`] for an answer in JSON.
pub fn post_json(
    url: &str,
    headers: &[(&str, &str)],
    payload: &Payload,
    scratch: &Path,
    stop: &Stop,
) -> Result<Value> {
    let bytes = post(url, headers, payload, scratch, stop)?;
    serde_json::from_slice(&bytes).context("the answer is not JSON")
}

/// A few random bits so two requests in the same millisecond write different files.
fn fastrand() -> u32 {
    let mut bytes = [0u8; 4];
    crate::platform::random(&mut bytes);
    u32::from_le_bytes(bytes)
}

/// A refused request: its status and the service's own message, never the request's headers.
#[derive(Debug)]
pub struct HttpError {
    pub status: u16,
    pub message: String,
}

impl std::fmt::Display for HttpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "HTTP {}: {}", self.status, self.message)
    }
}

impl std::error::Error for HttpError {}

#[cfg(test)]
mod tests {
    #[test]
    fn a_curl_error_keeps_no_header_or_key_line() {
        let stderr = b"* Trying 1.2.3.4
> x-goog-api-key: AIzaSECRET
< HTTP/2 401
curl: (6) Could not resolve host: example.invalid
";
        let text = super::curl_error(stderr);
        assert!(!text.contains("SECRET"), "{text}");
        assert!(text.contains("Could not resolve host"), "{text}");
    }

    use super::*;

    #[test]
    fn the_config_quotes_values_and_keeps_the_key_off_the_command_line() {
        let body = Path::new(r"C:\Users\a b\body.json");
        let json = serde_json::json!({});
        let headers = [("x-goog-api-key", "k\"e\\y\nx")];
        assert_eq!(
            config("https://x.dev/v1", &headers, &Payload::Json(&json), body),
            "url = \"https://x.dev/v1\"\nheader = \"x-goog-api-key: k\\\"e\\\\yx\"\n\
             header = \"Content-Type: application/json\"\n\
             data-binary = \"@C:\\\\Users\\\\a b\\\\body.json\"\n"
        );
        let wav = Path::new("/tmp/a.wav");
        let form = Payload::Form { fields: &[("model_id", "scribe_v1")], file: ("file", wav) };
        assert_eq!(
            config("https://x.dev/stt", &[], &form, body),
            "url = \"https://x.dev/stt\"\nform-string = \"model_id=scribe_v1\"\n\
             form = \"file=@/tmp/a.wav\"\n"
        );
    }
}
