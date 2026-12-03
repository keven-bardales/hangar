//! Go to definition across two files with the real servers. Each test skips, saying why, when
//! its server is not on `PATH`, so the suite passes on a machine without them.

use hangar_lsp::{Client, Position, ServerKind, find};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("hangar-lsp-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Servers answer with nothing, or only with the local import, while they index, so the
/// question is asked until the answer lands in `target` or `wait` passes; the last answer is
/// returned.
fn definition_within(
    client: &Client,
    file: &Path,
    at: Position,
    target: &str,
    wait: Duration,
) -> Vec<PathBuf> {
    let deadline = Instant::now() + wait;
    let mut last = Vec::new();
    loop {
        if let Ok(found) = client.definition(file, at) {
            last = found.into_iter().map(|l| l.path).collect::<Vec<_>>();
            if last.iter().any(|p| p.ends_with(target)) {
                return last;
            }
        }
        if Instant::now() > deadline {
            return last;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

#[test]
fn typescript_definition_jumps_to_the_imported_file() {
    let spec = match find(ServerKind::TypeScript) {
        Ok(spec) => spec,
        Err(missing) => {
            eprintln!("skipped: {missing}");
            return;
        }
    };
    let root = scratch("ts");
    std::fs::write(root.join("tsconfig.json"), r#"{"compilerOptions":{"strict":true}}"#).unwrap();
    let b = "export function total(): number {\n  return 1;\n}\n";
    let a = "import { total } from './b';\nexport const shown = total();\n";
    std::fs::write(root.join("b.ts"), b).unwrap();
    std::fs::write(root.join("a.ts"), a).unwrap();
    let client = match Client::start(&spec, &root) {
        Ok(client) => client,
        Err(e) => panic!("typescript-language-server is on PATH but did not start: {e}"),
    };
    client.open(&root.join("a.ts"), a).unwrap();
    // `total` in `shown = total()`.
    let found = definition_within(
        &client,
        &root.join("a.ts"),
        Position::new(1, 22),
        "b.ts",
        Duration::from_secs(30),
    );
    assert!(found.iter().any(|p| p.ends_with("b.ts")), "{found:?}");
    client.shutdown();
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn rust_definition_jumps_to_the_other_module() {
    let spec = match find(ServerKind::Rust) {
        Ok(spec) => spec,
        Err(missing) => {
            eprintln!("skipped: {missing}");
            return;
        }
    };
    let root = scratch("rs");
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"probe\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    let lib = "mod b;\npub fn shown() -> u32 {\n    b::total()\n}\n";
    std::fs::write(root.join("src/lib.rs"), lib).unwrap();
    std::fs::write(root.join("src/b.rs"), "pub fn total() -> u32 {\n    1\n}\n").unwrap();
    let client = match Client::start(&spec, &root) {
        Ok(client) => client,
        Err(e) => panic!("rust-analyzer is on PATH but did not start: {e}"),
    };
    client.open(&root.join("src/lib.rs"), lib).unwrap();
    // `total` in `b::total()`.
    let found = definition_within(
        &client,
        &root.join("src/lib.rs"),
        Position::new(2, 8),
        "b.rs",
        Duration::from_secs(120),
    );
    assert!(found.iter().any(|p| p.ends_with("b.rs")), "{found:?}");
    client.shutdown();
    let _ = std::fs::remove_dir_all(&root);
}
