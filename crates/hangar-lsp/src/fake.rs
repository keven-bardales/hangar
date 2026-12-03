//! A language server written for the tests: it runs in a thread on two pipes and answers with
//! fixed results, so the client is tested without any real server installed.

use crate::client::Client;
use crate::rpc;
use crate::types::path_to_uri;
use serde_json::{Value, json};
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Every message the fake server received, in order.
#[derive(Clone, Default)]
pub struct Log(Arc<(Mutex<Vec<Value>>, Condvar)>);

impl Log {
    fn push(&self, message: Value) {
        let (list, ready) = &*self.0;
        list.lock().unwrap_or_else(|e| e.into_inner()).push(message);
        ready.notify_all();
    }

    /// The first received message that matches, waiting up to five seconds for it.
    pub fn wait_for(&self, wanted: impl Fn(&Value) -> bool) -> Value {
        let (list, ready) = &*self.0;
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut seen = list.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(found) = seen.iter().find(|m| wanted(m)) {
                return found.clone();
            }
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "the fake server never received it; got {seen:?}");
            seen = ready.wait_timeout(seen, left).unwrap_or_else(|e| e.into_inner()).0;
        }
    }
}

pub fn root() -> PathBuf {
    std::env::temp_dir().join("hangar-lsp-fake")
}

/// A client connected to a fresh fake server.
pub fn client() -> (Client, Log) {
    let (client_reads, server_writes) = std::io::pipe().unwrap();
    let (server_reads, client_writes) = std::io::pipe().unwrap();
    let log = Log::default();
    let for_server = log.clone();
    let root = root();
    let for_thread = root.clone();
    std::thread::spawn(move || serve(server_reads, server_writes, &for_thread, &for_server));
    let client =
        Client::connect(Box::new(client_reads), Box::new(client_writes), None, &root, None)
            .unwrap();
    (client, log)
}

fn range(a: (u32, u32), b: (u32, u32)) -> Value {
    json!({"start": {"line": a.0, "character": a.1}, "end": {"line": b.0, "character": b.1}})
}

fn serve(reader: std::io::PipeReader, mut writer: std::io::PipeWriter, root: &Path, log: &Log) {
    let mut reader = BufReader::new(reader);
    let a = path_to_uri(&root.join("a.ts"));
    let b = path_to_uri(&root.join("b.ts"));
    while let Ok(Some(message)) = rpc::read_message(&mut reader) {
        log.push(message.clone());
        let method = message.get("method").and_then(Value::as_str).unwrap_or_default();
        let Some(id) = message.get("id").cloned() else {
            match method {
                "exit" => return,
                "textDocument/didOpen" => {
                    let note = json!({"jsonrpc": "2.0", "method": "textDocument/publishDiagnostics",
                        "params": {"uri": a, "diagnostics": []}});
                    let _ = rpc::write_message(&mut writer, &note);
                }
                _ => {}
            }
            continue;
        };
        let result = match method {
            "initialize" => {
                // A real server asks for its settings before it answers; the client must cope.
                let ask = json!({"jsonrpc": "2.0", "id": "cfg-1", "method": "workspace/configuration",
                    "params": {"items": [{"section": "typescript"}, {"section": "javascript"}]}});
                let _ = rpc::write_message(&mut writer, &ask);
                json!({"capabilities": {
                    "positionEncoding": "utf-8",
                    "textDocumentSync": 1,
                    "definitionProvider": true,
                    "referencesProvider": {},
                    "hoverProvider": true,
                    "documentSymbolProvider": true,
                    "renameProvider": {"prepareProvider": false},
                    "workspaceSymbolProvider": true,
                }})
            }
            "textDocument/definition" => json!([{
                "targetUri": b, "targetRange": range((2, 0), (5, 1)),
                "targetSelectionRange": range((3, 4), (3, 9)),
            }]),
            "textDocument/references" => json!([
                {"uri": a, "range": range((0, 9), (0, 14))},
                {"uri": b, "range": range((3, 4), (3, 9))},
            ]),
            "textDocument/hover" => {
                json!({"contents": {"language": "ts", "value": "function total(): number"}})
            }
            "textDocument/documentSymbol" => json!([{
                "name": "Cart", "kind": 5, "range": range((0, 0), (9, 1)),
                "selectionRange": range((0, 6), (0, 10)),
                "children": [{"name": "total", "kind": 6, "range": range((1, 2), (3, 3)),
                              "selectionRange": range((1, 2), (1, 7))}],
            }]),
            "workspace/symbol" => json!([{
                "name": "Cart", "kind": 5,
                "location": {"uri": b, "range": range((2, 13), (2, 17))},
            }]),
            "textDocument/rename" => {
                let name = message["params"]["newName"].clone();
                json!({"changes": {
                    a.clone(): [{"range": range((0, 9), (0, 14)), "newText": name}],
                    b.clone(): [{"range": range((3, 4), (3, 9)), "newText": name}],
                }})
            }
            "shutdown" => Value::Null,
            // Never answered, for the timeout test.
            "test/hang" => continue,
            "" => continue,
            _ => {
                let error = json!({"jsonrpc": "2.0", "id": id,
                    "error": {"code": -32601, "message": "no such method"}});
                let _ = rpc::write_message(&mut writer, &error);
                continue;
            }
        };
        let _ =
            rpc::write_message(&mut writer, &json!({"jsonrpc": "2.0", "id": id, "result": result}));
    }
}
