//! What Tailscale says about this machine, for the phone's setup: whether it is installed,
//! logged in, and publishing the phone server's port with `tailscale serve`.
//!
//! `tailscale` runs with fixed arguments and never through a shell, and a run that does not
//! answer within a few seconds is killed, so a stuck Tailscale cannot hold up the daemon.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::Read;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::{Duration, Instant};

/// How long one `tailscale` command may take.
const TIMEOUT: Duration = Duration::from_secs(8);

/// Tailscale on this machine, as the phone's setup screen shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    /// The `tailscale` command was found.
    pub installed: bool,
    /// It is logged in and connected.
    pub logged_in: bool,
    /// `tailscale serve` publishes the phone server's port.
    pub published: bool,
    /// The machine's `https://<machine>.<tailnet>.ts.net` address, when logged in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// What went wrong asking, when something did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl Status {
    /// The one thing to do next, in the window's language, or `None` when it is all set.
    pub fn next_step(&self) -> Option<&'static str> {
        match (self.installed, self.logged_in, self.published) {
            (false, _, _) => Some("Instalá Tailscale en esta máquina y en el teléfono."),
            (true, false, _) => Some("Iniciá sesión en Tailscale (tailscale up)."),
            (true, true, false) => Some("Publicá Hangar en tu red de Tailscale."),
            _ => None,
        }
    }
}

/// Asks Tailscale for its state and whether `port` is published.
pub fn status(port: u16) -> Status {
    let Some(program) = program() else {
        return Status::default();
    };
    let mut found = Status { installed: true, ..Status::default() };
    match run(&program, &["status", "--json"]) {
        Ok(out) => {
            let (logged_in, url) = read_status(&out);
            found.logged_in = logged_in;
            found.url = url;
        }
        Err(e) => found.error = Some(e),
    }
    if found.logged_in {
        match run(&program, &["serve", "status", "--json"]) {
            Ok(out) => {
                if let Some(url) = read_serve(&out, port) {
                    found.published = true;
                    found.url = Some(url);
                }
            }
            Err(e) => found.error = Some(e),
        }
    }
    found
}

/// Runs `tailscale serve --bg <port>`: publishes the phone server inside the tailnet.
pub fn serve(port: u16) -> Result<(), String> {
    let program = program().ok_or("Tailscale no está instalado")?;
    run(&program, &["serve", "--bg", &port.to_string()]).map(|_| ())
}

/// Whether `tailscale status --json` says it is logged in, and the machine's HTTPS address.
pub fn read_status(json: &str) -> (bool, Option<String>) {
    let Ok(value) = serde_json::from_str::<Value>(json) else {
        return (false, None);
    };
    let running = value["BackendState"].as_str() == Some("Running");
    let url = value["Self"]["DNSName"]
        .as_str()
        .map(|name| name.trim_end_matches('.'))
        .filter(|name| !name.is_empty())
        .map(|name| format!("https://{name}"));
    (running, url.filter(|_| running))
}

/// The HTTPS address that `tailscale serve status --json` proxies to `port` on this machine.
pub fn read_serve(json: &str, port: u16) -> Option<String> {
    let value = serde_json::from_str::<Value>(json).ok()?;
    let web = value["Web"].as_object()?;
    let targets = [
        format!("http://127.0.0.1:{port}"),
        format!("http://localhost:{port}"),
        format!("127.0.0.1:{port}"),
        format!("localhost:{port}"),
        port.to_string(),
    ];
    for (host, site) in web {
        let Some(handlers) = site["Handlers"].as_object() else { continue };
        let proxies = handlers.values().filter_map(|h| h["Proxy"].as_str());
        if proxies.into_iter().any(|p| targets.iter().any(|t| p.trim_end_matches('/') == t)) {
            let host = host.strip_suffix(":443").unwrap_or(host);
            return Some(format!("https://{host}"));
        }
    }
    None
}

/// Where the `tailscale` command is: on the `PATH`, or where its installer puts it.
fn program() -> Option<PathBuf> {
    let name = if cfg!(windows) { "tailscale.exe" } else { "tailscale" };
    let on_path = std::env::var_os("PATH")
        .into_iter()
        .flat_map(|p| std::env::split_paths(&p).map(|dir| dir.join(name)).collect::<Vec<_>>());
    let installed: Vec<PathBuf> = if cfg!(windows) {
        std::env::var_os("ProgramFiles")
            .map(|dir| PathBuf::from(dir).join("Tailscale").join(name))
            .into_iter()
            .collect()
    } else if cfg!(target_os = "macos") {
        vec![PathBuf::from("/Applications/Tailscale.app/Contents/MacOS/Tailscale")]
    } else {
        Vec::new()
    };
    on_path.chain(installed).find(|path| path.is_file())
}

/// Runs `program` with `args` and returns what it printed, or what went wrong.
fn run(program: &PathBuf, args: &[&str]) -> Result<String, String> {
    let mut child = crate::platform::command(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("no pude correr tailscale: {e}"))?;
    let reader = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut text = String::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_string(&mut text);
            }
            text
        })
    };
    let out = reader(child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let err = reader(child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() > TIMEOUT => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("tailscale no contestó a tiempo".into());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(40)),
            Err(e) => return Err(format!("tailscale: {e}")),
        }
    };
    let out = out.join().unwrap_or_default();
    let err = err.join().unwrap_or_default();
    match status.success() {
        true => Ok(out),
        false => {
            let why = err.trim();
            let why = if why.is_empty() { out.trim() } else { why };
            Err(format!("tailscale {}: {}", args.join(" "), why.lines().next().unwrap_or("falló")))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_logged_in_machine_has_its_https_name() {
        let json = r#"{"BackendState":"Running","Self":{"DNSName":"box.tail1.ts.net."}}"#;
        assert_eq!(read_status(json), (true, Some("https://box.tail1.ts.net".into())));
        let out = r#"{"BackendState":"NeedsLogin","Self":{"DNSName":""}}"#;
        assert_eq!(read_status(out), (false, None));
        assert_eq!(read_status("not json"), (false, None));
    }

    #[test]
    fn the_published_port_is_found_in_serve_status() {
        let json = r#"{"TCP":{"443":{"HTTPS":true}},"Web":{"box.tail1.ts.net:443":
            {"Handlers":{"/":{"Proxy":"http://127.0.0.1:4477"}}}}}"#;
        assert_eq!(read_serve(json, 4477), Some("https://box.tail1.ts.net".into()));
        assert_eq!(read_serve(json, 4478), None);
        assert_eq!(read_serve("{}", 4477), None);
        let other_port =
            r#"{"Web":{"box.ts.net:8443":{"Handlers":{"/":{"Proxy":"http://127.0.0.1:4477"}}}}}"#;
        assert_eq!(read_serve(other_port, 4477), Some("https://box.ts.net:8443".into()));
    }

    #[test]
    fn the_next_step_follows_what_is_missing() {
        assert!(Status::default().next_step().unwrap().contains("Instalá"));
        let all = Status { installed: true, logged_in: true, published: true, ..Status::default() };
        assert_eq!(all.next_step(), None);
    }
}
