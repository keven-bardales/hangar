//! The local dev servers Portless Studio names, matched to the worktree each one runs from.
//!
//! Portless keeps its routes in `~/.portless/routes.json` (hostname and port) and its proxy's
//! port in `~/.portless/proxy.port`; Portless Studio records which project folder each route
//! belongs to in `<config dir>/portless-studio/route-projects.json`, keyed by the hostname
//! without `.localhost`. Hangar only reads these files.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The port the Portless proxy listens on when its file does not say.
const DEFAULT_PROXY_PORT: u16 = 1355;

/// How long a server gets to accept a connection before it counts as down.
const PROBE_TIMEOUT: Duration = Duration::from_millis(150);

/// One named local server.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Route {
    /// Its name, the hostname without `.localhost`: `run-51.app.runway`.
    pub name: String,
    /// What a browser opens: `http://run-51.app.runway.localhost:1355`.
    pub url: String,
    /// The port the server itself listens on.
    pub port: u16,
    /// Whether it accepted a connection the last time it was asked.
    #[serde(default)]
    pub alive: bool,
}

/// Every route with its worktree, from the text of the three files.
pub fn parse(routes: &str, projects: &str, proxy_port: Option<&str>) -> Vec<(PathBuf, Route)> {
    let proxy = proxy_port.and_then(|p| p.trim().parse::<u16>().ok()).unwrap_or(DEFAULT_PROXY_PORT);
    let projects: Value = serde_json::from_str(projects).unwrap_or(Value::Null);
    let folders: HashMap<&str, &str> = projects["routeProjects"]
        .as_object()
        .map(|map| {
            map.iter()
                .filter_map(|(name, project)| Some((name.as_str(), project["path"].as_str()?)))
                .collect()
        })
        .unwrap_or_default();
    let routes: Vec<Value> = serde_json::from_str(routes).unwrap_or_default();
    routes
        .iter()
        .filter_map(|route| {
            let host = route["hostname"].as_str()?;
            let port = u16::try_from(route["port"].as_u64()?).ok()?;
            let name = host.strip_suffix(".localhost").unwrap_or(host);
            let folder = folders.get(name)?;
            let url = format!("http://{host}:{proxy}");
            Some((PathBuf::from(folder), Route { name: name.into(), url, port, alive: false }))
        })
        .collect()
}

/// The routes Portless knows of now, with their worktrees; empty without Portless.
pub fn read() -> Vec<(PathBuf, Route)> {
    let home = crate::config::home().join(".portless");
    let Ok(routes) = std::fs::read_to_string(home.join("routes.json")) else { return Vec::new() };
    let projects = dirs::config_dir()
        .map(|dir| dir.join("portless-studio/route-projects.json"))
        .and_then(|file| std::fs::read_to_string(file).ok())
        .unwrap_or_default();
    let proxy = std::fs::read_to_string(home.join("proxy.port")).ok();
    parse(&routes, &projects, proxy.as_deref())
}

/// Whether a server answers on its port on this machine.
pub fn answers(port: u16) -> bool {
    TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], port)), PROBE_TIMEOUT).is_ok()
}

/// Whether two folders are the same worktree, ignoring case and separators on Windows.
pub fn same_folder(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    let plain = |p: &Path| p.to_string_lossy().replace('\\', "/").trim_end_matches('/').to_string();
    match crate::platform::Os::CURRENT {
        crate::platform::Os::Windows => plain(a).eq_ignore_ascii_case(&plain(b)),
        _ => plain(a) == plain(b),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_are_matched_to_the_worktree_studio_recorded() {
        let routes = r#"[
            {"hostname":"studio.localhost","port":4949,"pid":0},
            {"hostname":"run-51.app.runway.localhost","port":4295,"pid":0},
            {"hostname":"broken","port":99999}
        ]"#;
        let projects = r#"{"routeProjects":{
            "run-51.app.runway":{"name":"runway","path":"C:\\w\\runway\\run-51"}
        }}"#;
        let found = parse(routes, projects, Some("1355\n"));
        assert_eq!(
            found,
            vec![(
                PathBuf::from("C:\\w\\runway\\run-51"),
                Route {
                    name: "run-51.app.runway".into(),
                    url: "http://run-51.app.runway.localhost:1355".into(),
                    port: 4295,
                    alive: false
                }
            )]
        );
        assert!(parse("not json", projects, None).is_empty());
        assert_eq!(
            parse(routes, projects, None)[0].1.url,
            "http://run-51.app.runway.localhost:1355"
        );
    }

    #[test]
    fn a_server_that_listens_answers_and_a_closed_port_does_not() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        assert!(answers(port));
        drop(listener);
        assert!(!answers(port));
    }
}
