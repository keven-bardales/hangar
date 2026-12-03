//! Files, review and code through the real `hangard` on a scratch profile and a scratch git
//! repository: quick open, the tree, waiting for a change, a session's review with viewed
//! marks that survive a daemon restart, and a language request with no server.

use hangar_client::code::{CodeAnswer, CodeRequest, Cursor, Point, ReviewBase, ReviewFrom};
use hangar_client::{Client, Event, Options};
use hangar_proto::Endpoint;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(90);

struct Scratch {
    root: PathBuf,
    daemon: Option<Child>,
}

impl Drop for Scratch {
    fn drop(&mut self) {
        stop(&mut self.daemon);
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn stop(daemon: &mut Option<Child>) {
    if let Some(mut daemon) = daemon.take() {
        let _ = daemon.kill();
        let _ = daemon.wait();
    }
}

/// `hangard` sits beside this test's folder in the target directory once it is built.
fn hangard() -> PathBuf {
    let exe = std::env::current_exe().expect("the test knows where it runs");
    let name = format!("hangard{}", std::env::consts::EXE_SUFFIX);
    let found = exe.ancestors().skip(1).map(|dir| dir.join(&name)).find(|path| path.is_file());
    found.unwrap_or_else(|| {
        panic!("no {name} above {}: build it with cargo build -p hangard", exe.display())
    })
}

fn git(repo: &Path, args: &[&str]) {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

fn commit(repo: &Path) {
    git(repo, &["add", "-A"]);
    git(repo, &["commit", "-q", "-m", "c"]);
}

fn start_daemon(profile: &Path) -> Child {
    Command::new(hangard())
        .arg("--profile")
        .arg(profile)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

fn connect(endpoint: &Endpoint) -> (Client, Receiver<Event>) {
    let options = Options { client: "e2e code".into(), window: false };
    let (client, rx) = Client::start(endpoint.clone(), options, || ()).unwrap();
    let until = Instant::now() + WAIT;
    loop {
        let left = until.checked_duration_since(Instant::now()).expect("never connected");
        if let Ok(Event::Connected { .. }) = rx.recv_timeout(left) {
            return (client, rx);
        }
    }
}

fn ask(client: &Client, request: CodeRequest) -> CodeAnswer {
    match client.code_within(request.clone(), WAIT) {
        Ok(answer) => answer,
        Err(e) => panic!("{request:?} failed: {e}"),
    }
}

fn review(client: &Client) -> (ReviewFrom, Vec<(String, bool)>) {
    let request = CodeRequest::Review { session: "s1".into(), base: ReviewBase::Session };
    match ask(client, request) {
        CodeAnswer::Review { from, files, .. } => {
            (from, files.into_iter().map(|f| (f.diff.path, f.viewed)).collect())
        }
        other => panic!("not a review: {other:?}"),
    }
}

fn wait_until<T>(what: &str, mut found: impl FnMut() -> Option<T>) -> T {
    let until = Instant::now() + WAIT;
    while Instant::now() < until {
        if let Some(found) = found() {
            return found;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    panic!("never saw {what}");
}

#[test]
fn a_client_opens_files_reviews_a_session_and_its_marks_outlive_the_daemon() {
    let root = std::env::temp_dir().join(format!("hangar-client-code-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let mut scratch = Scratch { root: root.clone(), daemon: None };
    let (profile, repo) = (root.join("profile"), root.join("repo"));
    std::fs::create_dir_all(profile.join("config")).unwrap();
    std::fs::create_dir_all(repo.join("src")).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("src/cart.service.ts"), "export class Cart {}\n").unwrap();
    std::fs::write(repo.join("notes.md"), "# notes\n").unwrap();
    commit(&repo);
    let config = serde_json::json!({
        "repos": [],
        "workspaces_dir": root.join("workspaces"),
        "command": "echo started",
        "chats_dir": root.join("chats"),
        "phone": {"enabled": false},
        "panes": [{"id": "s1", "cwd": repo, "name": "work"}],
    });
    std::fs::write(profile.join("config/config.json"), config.to_string()).unwrap();
    scratch.daemon = Some(start_daemon(&profile));
    let user = std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_default();
    let endpoint = Endpoint::for_state(&profile.join("state"), false, &user);
    let (client, _rx) = connect(&endpoint);

    let query = CodeRequest::Query {
        worktree: repo.clone(),
        text: "cart".into(),
        limit: 10,
        recent: Vec::new(),
    };
    let CodeAnswer::Files { paths, total } = ask(&client, query) else { panic!() };
    assert_eq!((paths, total), (vec!["src/cart.service.ts".to_string()], 2));
    let rows = CodeRequest::Rows { worktree: repo.clone(), expanded: vec!["src".into()] };
    let CodeAnswer::Rows { rows } = ask(&client, rows) else { panic!() };
    let labels: Vec<&str> = rows.iter().map(|r| r.label.as_str()).collect();
    assert_eq!(labels, ["src", "cart.service.ts", "notes.md"]);

    let elsewhere = client
        .code_within(CodeRequest::Rows { worktree: root.clone(), expanded: Vec::new() }, WAIT);
    assert!(elsewhere.unwrap_err().contains("ninguna sesión"), "only a session's folder");

    // Waking the session records the commit it starts from.
    assert_eq!(review(&client).0, ReviewFrom::BranchBase);
    client.wake("s1");
    wait_until("the start commit", || {
        (review(&client).0 == ReviewFrom::SessionStart).then_some(())
    });
    std::fs::write(repo.join("src/added.ts"), "export const a = 1;\n").unwrap();
    commit(&repo);
    std::fs::write(repo.join("src/cart.service.ts"), "export class Cart { total = 0; }\n").unwrap();
    let (_, files) = review(&client);
    assert_eq!(
        files,
        [("src/added.ts".into(), false), ("src/cart.service.ts".into(), false)],
        "the session's commit and its uncommitted edit"
    );
    let set = CodeRequest::SetViewed {
        session: "s1".into(),
        base: ReviewBase::Session,
        path: "src/cart.service.ts".into(),
        viewed: true,
    };
    assert!(matches!(ask(&client, set), CodeAnswer::Viewed { viewed: true, .. }));

    let watch = CodeRequest::Watch { worktree: repo.clone(), since: 0, wait_ms: 0 };
    let CodeAnswer::Changed { generation, .. } = ask(&client, watch) else { panic!() };
    let writing = repo.join("src/late.ts");
    let writer = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        std::fs::write(writing, "export {};\n").unwrap();
    });
    // A batch from the edits above can still arrive first, as it does on Linux; wait past it.
    let mut since = generation;
    let until = Instant::now() + WAIT;
    loop {
        let watch = CodeRequest::Watch { worktree: repo.clone(), since, wait_ms: 20_000 };
        let CodeAnswer::Changed { generation, paths, .. } = ask(&client, watch) else { panic!() };
        if paths.iter().any(|p| p == "src/late.ts") {
            break;
        }
        assert!(Instant::now() < until, "src/late.ts never showed: {paths:?}");
        since = generation;
    }
    writer.join().unwrap();
    std::fs::remove_file(repo.join("src/late.ts")).unwrap();

    let notes = CodeRequest::Definition {
        cursor: Cursor {
            worktree: repo.clone(),
            path: "notes.md".into(),
            at: Point { line: 0, column: 2 },
            text: None,
        },
    };
    assert!(matches!(ask(&client, notes), CodeAnswer::Unavailable { server: None, .. }));
    client.stop();

    stop(&mut scratch.daemon);
    scratch.daemon = Some(start_daemon(&profile));
    let (client, _rx) = connect(&endpoint);
    let (from, files) = review(&client);
    assert_eq!(from, ReviewFrom::SessionStart, "the start commit is kept in the state folder");
    assert_eq!(files[1], ("src/cart.service.ts".into(), true), "the mark outlived the daemon");
    std::fs::write(repo.join("src/cart.service.ts"), "export class Cart { total = 1; }\n").unwrap();
    assert_eq!(review(&client).1[1], ("src/cart.service.ts".into(), false), "changed again");
    client.stop();
}
