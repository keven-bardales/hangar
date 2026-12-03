//! The browsers a session's tools started, and where their DevTools endpoint listens.
//!
//! Hangar never starts or ends a browser. It looks under a session's process tree for a
//! Chromium-family browser (the one the Playwright MCP server launched, for example) and reads
//! the port it opened for the Chrome DevTools Protocol: `--remote-debugging-port=<n>` on its
//! command line, or, for `--remote-debugging-port=0`, the `DevToolsActivePort` file Chrome
//! writes into its profile folder. A browser driven only over a pipe (Playwright's default) has
//! no port; [`mcp_config`] is the Playwright MCP config Hangar points its sessions at so their
//! browser opens one. See `docs/browser-view.md`.

use crate::platform::process::{Process, Processes};
use std::path::{Path, PathBuf};

/// The environment variable the Playwright MCP server reads its config file from.
pub const MCP_CONFIG_ENV: &str = "PLAYWRIGHT_MCP_CONFIG";

/// What Hangar's Playwright MCP config holds: one more launch argument, asking the browser to
/// open a DevTools port on a free local port, written to `DevToolsActivePort`.
pub const MCP_CONFIG: &str = "{\n  \"browser\": {\n    \"launchOptions\": {\n      \"args\": [\"--remote-debugging-port=0\"]\n    }\n  }\n}\n";

/// Program names of the Chromium family, as process lists give them (Linux cuts names at 15
/// characters, so `chrome-headless-shell` reads `chrome-headless`).
const BROWSERS: [&str; 9] = [
    "chrome",
    "chromium",
    "chromium-browser",
    "google-chrome",
    "msedge",
    "chrome-headless",
    "headless_shell",
    "brave",
    "thorium",
];

/// One browser found under a session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub pid: u32,
    /// The program, `chrome` or `msedge`.
    pub program: String,
    /// The DevTools port, `None` when the browser opened none.
    pub port: Option<u16>,
    /// The browser's own WebSocket path, `/devtools/browser/<id>`, when Chrome wrote it.
    pub ws_path: Option<String>,
    pub headless: bool,
    /// Its profile folder, when its command line names one.
    pub profile: Option<PathBuf>,
}

/// Whether a process name is a Chromium-family browser.
pub fn is_browser(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    BROWSERS.iter().any(|b| name == *b || name.starts_with("chrome-headless"))
}

/// Every process started, directly or not, by `root`, `root` excluded, parents first.
pub fn descendants(all: &[Process], root: u32) -> Vec<Process> {
    let mut found: Vec<Process> = Vec::new();
    let mut frontier = vec![root];
    while let Some(parent) = frontier.pop() {
        for p in all.iter().filter(|p| p.parent == parent && p.pid != root && p.pid != 0) {
            if !found.iter().any(|f| f.pid == p.pid) {
                found.push(p.clone());
                frontier.push(p.pid);
            }
        }
    }
    found
}

/// The value of `--<name>=value` among `args`, the last one winning as Chrome reads them.
fn flag<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    let prefix = format!("--{name}=");
    args.iter().rev().find_map(|a| a.strip_prefix(prefix.as_str()))
}

/// A `DevToolsActivePort` file: the port on the first line, the browser's WebSocket path on
/// the second.
pub fn parse_active_port(text: &str) -> Option<(u16, Option<String>)> {
    let mut lines = text.lines();
    let port: u16 = lines.next()?.trim().parse().ok()?;
    if port == 0 {
        return None;
    }
    let path = lines.next().map(str::trim).filter(|p| p.starts_with('/')).map(String::from);
    Some((port, path))
}

/// Reads a browser's endpoint from its arguments, using `read` for its profile's
/// `DevToolsActivePort`. `None` for a renderer, GPU or other helper process.
pub fn from_args(
    pid: u32,
    program: &str,
    args: &[String],
    read: impl Fn(&Path) -> Option<String>,
) -> Option<Found> {
    if flag(args, "type").is_some() {
        return None;
    }
    let profile = flag(args, "user-data-dir").map(PathBuf::from);
    let headless = args.iter().any(|a| a == "--headless" || a.starts_with("--headless="));
    let asked: Option<u16> = flag(args, "remote-debugging-port").and_then(|p| p.parse().ok());
    let active = profile.as_deref().and_then(|dir| read(&dir.join("DevToolsActivePort")));
    let active = active.as_deref().and_then(parse_active_port);
    let (port, ws_path) = match (asked, active) {
        // A fixed port: the file, when it is there, says the same and adds the path.
        (Some(asked), Some((port, path))) if asked == port => (Some(port), path),
        (Some(asked), _) if asked != 0 => (Some(asked), None),
        // Port 0 means "pick one", which only the file tells.
        (Some(_), Some((port, path))) => (Some(port), path),
        (Some(_), None) => (None, None),
        // No port asked: a file left from an earlier run with a port is not this browser's.
        (None, _) => (None, None),
    };
    Some(Found { pid, program: program.to_string(), port, ws_path, headless, profile })
}

/// The browsers under the process `root`, outermost first: a browser started by another one
/// (its helpers are skipped by their `--type`) is not listed twice.
pub fn under(processes: &dyn Processes, root: u32) -> Vec<Found> {
    let all = processes.all();
    let tree = descendants(&all, root);
    let mut found: Vec<Found> = Vec::new();
    for p in tree.iter().filter(|p| is_browser(&p.name)) {
        // A browser whose parent is a browser is its helper or a crash handler.
        if tree.iter().any(|q| q.pid == p.parent && is_browser(&q.name)) {
            continue;
        }
        let Some(args) = processes.cmdline(p.pid) else {
            found.push(Found {
                pid: p.pid,
                program: p.name.clone(),
                port: None,
                ws_path: None,
                headless: false,
                profile: None,
            });
            continue;
        };
        let read = |path: &Path| std::fs::read_to_string(path).ok();
        if let Some(browser) = from_args(p.pid, &p.name, &args, read) {
            found.push(browser);
        }
    }
    found
}

/// Writes Hangar's Playwright MCP config into `dir` when it is missing or differs, and returns
/// its path; `None` when it cannot be written.
pub fn mcp_config(dir: &Path) -> Option<PathBuf> {
    let path = dir.join("playwright-mcp.json");
    if std::fs::read_to_string(&path).ok().as_deref() == Some(MCP_CONFIG) {
        return Some(path);
    }
    std::fs::create_dir_all(dir).ok()?;
    std::fs::write(&path, MCP_CONFIG).ok()?;
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proc(pid: u32, parent: u32, name: &str) -> Process {
        Process { pid, parent, name: name.into() }
    }

    fn args(line: &[&str]) -> Vec<String> {
        line.iter().map(|a| a.to_string()).collect()
    }

    struct Fake {
        all: Vec<Process>,
        lines: Vec<(u32, Vec<String>)>,
    }

    impl Processes for Fake {
        fn all(&self) -> Vec<Process> {
            self.all.clone()
        }
        fn one(&self, pid: u32) -> Option<Process> {
            self.all.iter().find(|p| p.pid == pid).cloned()
        }
        fn environ(&self, _: u32) -> Option<Vec<u8>> {
            None
        }
        fn cmdline(&self, pid: u32) -> Option<Vec<String>> {
            self.lines.iter().find(|(p, _)| *p == pid).map(|(_, a)| a.clone())
        }
    }

    #[test]
    fn browser_names_of_both_systems_are_known() {
        for name in ["chrome", "msedge", "chromium", "chrome-headless", "Chrome"] {
            assert!(is_browser(name), "{name}");
        }
        for name in ["node", "claude", "chromedriver", "firefox"] {
            assert!(!is_browser(name), "{name}");
        }
    }

    #[test]
    fn descendants_follow_the_whole_tree_and_nothing_else() {
        let all = [
            proc(10, 1, "bash"),
            proc(11, 10, "claude"),
            proc(12, 11, "node"),
            proc(13, 12, "chrome"),
            proc(14, 13, "chrome"),
            proc(20, 1, "chrome"),
        ];
        let pids: Vec<u32> = descendants(&all, 10).iter().map(|p| p.pid).collect();
        assert_eq!(pids, vec![11, 12, 13, 14]);
        assert!(descendants(&all, 99).is_empty());
    }

    #[test]
    fn an_active_port_file_gives_the_port_and_the_browser_path() {
        assert_eq!(
            parse_active_port("53101\n/devtools/browser/ab-12\n"),
            Some((53101, Some("/devtools/browser/ab-12".into())))
        );
        assert_eq!(parse_active_port("9222"), Some((9222, None)));
        assert_eq!(parse_active_port("0\n/x"), None);
        assert_eq!(parse_active_port("port\n"), None);
        assert_eq!(parse_active_port(""), None);
    }

    #[test]
    fn a_fixed_port_on_the_command_line_is_the_endpoint() {
        let line = args(&["chrome", "--remote-debugging-port=9333", "--headless"]);
        let found = from_args(5, "chrome", &line, |_| None).unwrap();
        assert_eq!(found.port, Some(9333));
        assert!(found.headless);
    }

    #[test]
    fn port_zero_reads_the_port_chrome_picked_from_its_profile() {
        let line = args(&[
            "chrome",
            "--user-data-dir=/p/mcp",
            "--remote-debugging-pipe",
            "--remote-debugging-port=0",
        ]);
        let read = |path: &Path| {
            (path == Path::new("/p/mcp").join("DevToolsActivePort"))
                .then(|| "41000\n/devtools/browser/x\n".to_string())
        };
        let found = from_args(5, "chrome", &line, read).unwrap();
        assert_eq!(found.port, Some(41000));
        assert_eq!(found.ws_path.as_deref(), Some("/devtools/browser/x"));
        assert_eq!(found.profile, Some(PathBuf::from("/p/mcp")));
    }

    #[test]
    fn a_pipe_only_browser_is_found_without_a_port_even_with_an_old_file() {
        let line = args(&["chrome", "--user-data-dir=/p/mcp", "--remote-debugging-pipe"]);
        let found = from_args(5, "chrome", &line, |_| Some("41000\n".into())).unwrap();
        assert_eq!(found.port, None);
    }

    #[test]
    fn helper_processes_are_not_browsers() {
        let line = args(&["chrome", "--type=renderer", "--remote-debugging-port=9222"]);
        assert_eq!(from_args(5, "chrome", &line, |_| None), None);
    }

    #[test]
    fn under_a_session_lists_its_browser_once_and_skips_others() {
        let fake = Fake {
            all: vec![
                proc(10, 1, "claude"),
                proc(12, 10, "node"),
                proc(13, 12, "chrome"),
                proc(14, 13, "chrome"),
                proc(20, 1, "chrome"),
            ],
            lines: vec![
                (13, args(&["chrome", "--remote-debugging-port=9500"])),
                (14, args(&["chrome", "--type=gpu-process"])),
                (20, args(&["chrome", "--remote-debugging-port=9222"])),
            ],
        };
        let found = under(&fake, 10);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!((found[0].pid, found[0].port), (13, Some(9500)));
    }

    #[test]
    fn the_mcp_config_is_written_once_and_asks_for_a_port() {
        let dir = std::env::temp_dir().join(format!("hangar-browser-{}", std::process::id()));
        let path = mcp_config(&dir).unwrap();
        let value: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(value["browser"]["launchOptions"]["args"][0], "--remote-debugging-port=0");
        assert_eq!(mcp_config(&dir), Some(path));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
