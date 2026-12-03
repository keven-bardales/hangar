//! The wire format of the Language Server Protocol: a `Content-Length` header, a blank line and
//! a JSON-RPC 2.0 message in UTF-8.

use serde_json::Value;
use std::io::{self, BufRead, Write};

/// A message larger than this is a broken stream, not a real reply: even a full workspace
/// symbol list of a monorepo stays well under it.
const MAX_MESSAGE_BYTES: usize = 64 * 1024 * 1024;

/// Writes one message with its header and flushes, so the server sees it at once.
pub fn write_message(writer: &mut impl Write, message: &Value) -> io::Result<()> {
    let body = serde_json::to_vec(message).map_err(io::Error::other)?;
    write!(writer, "Content-Length: {}\r\n\r\n", body.len())?;
    writer.write_all(&body)?;
    writer.flush()
}

/// Reads one message. `Ok(None)` is a clean end of stream between messages.
pub fn read_message(reader: &mut impl BufRead) -> io::Result<Option<Value>> {
    let mut length: Option<usize> = None;
    let mut line = String::new();
    let mut read_any = false;
    loop {
        line.clear();
        let read = reader.read_line(&mut line)?;
        if read == 0 {
            if read_any {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "stream ended in a header",
                ));
            }
            return Ok(None);
        }
        read_any = true;
        let header = line.trim_end_matches(['\r', '\n']);
        if header.is_empty() {
            break;
        }
        let Some((name, value)) = header.split_once(':') else {
            return Err(invalid(format!("header without a colon: {header:?}")));
        };
        if name.trim().eq_ignore_ascii_case("content-length") {
            let parsed = value
                .trim()
                .parse::<usize>()
                .map_err(|_| invalid(format!("bad Content-Length: {value:?}")))?;
            length = Some(parsed);
        }
    }
    let length = length.ok_or_else(|| invalid("message without Content-Length".into()))?;
    if length > MAX_MESSAGE_BYTES {
        return Err(invalid(format!("message of {length} bytes is over the limit")));
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    serde_json::from_slice(&body).map(Some).map_err(|e| invalid(format!("body is not JSON: {e}")))
}

fn invalid(message: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Cursor;

    #[test]
    fn a_written_message_reads_back_the_same() {
        let mut buffer = Vec::new();
        let message =
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"á": "ü"}});
        write_message(&mut buffer, &message).unwrap();
        let text = String::from_utf8(buffer.clone()).unwrap();
        let body_len = serde_json::to_vec(&message).unwrap().len();
        assert!(text.starts_with(&format!("Content-Length: {body_len}\r\n\r\n")));
        let mut reader = Cursor::new(buffer);
        assert_eq!(read_message(&mut reader).unwrap(), Some(message));
        assert_eq!(read_message(&mut reader).unwrap(), None, "clean end after the last message");
    }

    #[test]
    fn extra_headers_and_header_case_are_accepted() {
        let body = r#"{"jsonrpc":"2.0","id":2,"result":null}"#;
        let raw = format!(
            "content-length: {}\r\nContent-Type: application/vscode-jsonrpc; charset=utf-8\r\n\r\n{body}",
            body.len()
        );
        let found = read_message(&mut Cursor::new(raw.into_bytes())).unwrap().unwrap();
        assert_eq!(found["id"], 2);
    }

    #[test]
    fn a_missing_length_or_a_cut_body_is_an_error() {
        let no_length = "Content-Type: x\r\n\r\n{}".to_string();
        assert!(read_message(&mut Cursor::new(no_length.into_bytes())).is_err());
        let cut = "Content-Length: 50\r\n\r\n{}".to_string();
        assert!(read_message(&mut Cursor::new(cut.into_bytes())).is_err());
        let cut_header = "Content-Length: 5".to_string();
        assert!(read_message(&mut Cursor::new(cut_header.into_bytes())).is_err());
    }
}
