//! With the GNU toolchain, the WebView2 loader is a DLL the program needs beside it at start.
//! `webview2-com-sys` unpacks it into its own build folder; this copies the one for the target
//! into the profile folder (`target/<profile>/`), next to `hangar-view.exe`. An installer has
//! to ship it with the program too.

use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let windows = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows");
    let gnu = std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu");
    if !(windows && gnu) {
        return;
    }
    let arch = match std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("x86_64") => "x64",
        Ok("x86") => "x86",
        Ok("aarch64") => "arm64",
        _ => return,
    };
    let Ok(out) = std::env::var("OUT_DIR") else { return };
    // The profile folder is the one that holds `build`.
    let Some(profile) = Path::new(&out).ancestors().find(|p| p.join("build").is_dir()) else {
        return;
    };
    let Some(dll) = find(&profile.join("build"), arch) else {
        println!("cargo:warning=WebView2Loader.dll not found; hangar-view will not start");
        return;
    };
    if let Err(e) = std::fs::copy(&dll, profile.join("WebView2Loader.dll")) {
        println!("cargo:warning=could not copy WebView2Loader.dll: {e}");
    }
}

/// `<arch>/WebView2Loader.dll` under a `webview2-com-sys` build folder.
fn find(build: &Path, arch: &str) -> Option<PathBuf> {
    let mut stack = vec![build.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).ok()?.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if path.is_dir() && (dir == build && !name.starts_with("webview2-com-sys")) {
                continue;
            }
            if path.is_dir() {
                stack.push(path);
            } else if name == "WebView2Loader.dll"
                && path.parent().and_then(|p| p.file_name()).is_some_and(|p| p == arch)
            {
                return Some(path);
            }
        }
    }
    None
}
