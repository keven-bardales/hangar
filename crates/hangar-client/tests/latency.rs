//! How long a key takes to come back as an echo, through the real `hangard` on a scratch
//! profile: idle, and while every session prints the way Claude Code does when it works (a
//! spinner line rewritten 30 times a second and words streaming below it). It is a
//! measurement, not a check, so it is ignored by default:
//!
//! `cargo test -p hangar-client --test latency -- --ignored --nocapture --test-threads=1`
//!
//! With `HANGAR_TRACE_LATENCY=1` the daemon's own timings go to `<scratch>/hangard.log`,
//! which the test prints the path of and keeps.

use hangar_client::{Client, Event, Notice, Options};
use hangar_proto::Endpoint;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(60);
/// Keys typed per scenario, one at a time, each after the last one's echo.
const KEYS: usize = 40;
const ROWS: u16 = 30;

/// Claude Code at work: a spinner line rewritten 30 times a second near the bottom and a
/// streaming line below it every third frame, each drawn with the cursor saved and put back,
/// so the prompt being typed into keeps its place. Started in the background, so the shell
/// after it takes the keys.
const SPINNER: &str = r#"$| = 1;
my $i = 0;
while (1) {
    $i++;
    printf "\e7\e[28;1H\e[2K* Shivering... (%ds, %d tokens)\e8", $i / 30, $i;
    printf "\e7\e[29;1H\e[2K%s\e8", "word " x (($i / 3) % 14 + 1) if $i % 3 == 0;
    select(undef, undef, undef, 0.033);
}
"#;

struct Scratch {
    root: PathBuf,
    daemon: Option<Child>,
    keep: bool,
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if let Some(mut daemon) = self.daemon.take() {
            let _ = daemon.kill();
            let _ = daemon.wait();
        }
        if !self.keep {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }
}

fn hangard() -> PathBuf {
    let exe = std::env::current_exe().expect("the test knows where it runs");
    let name = format!("hangard{}", std::env::consts::EXE_SUFFIX);
    let found = exe.ancestors().skip(1).map(|dir| dir.join(&name)).find(|path| path.is_file());
    found.unwrap_or_else(|| panic!("no {name}: build it with cargo build -p hangard"))
}

fn event(rx: &Receiver<Event>, what: &str, mut pick: impl FnMut(Event) -> bool) {
    let until = Instant::now() + WAIT;
    while let Some(left) = until.checked_duration_since(Instant::now()) {
        match rx.recv_timeout(left) {
            Ok(event) => {
                if pick(event) {
                    return;
                }
            }
            Err(_) => break,
        }
    }
    panic!("never heard {what}");
}

/// How the sessions of one measurement print while the first one is typed into.
#[derive(Clone, Copy)]
struct Load {
    /// Whether the session typed into prints too, like Claude Code working.
    typed_prints: bool,
    /// How many other sessions print, like subagents and other agents.
    others: usize,
}

/// Types `KEYS` letters into the first session and returns each key's time to its echo on
/// the client's grid.
fn measure(name: &str, load: Load) -> Vec<Duration> {
    let sessions = load.others + 1;
    let root = std::env::temp_dir().join(format!("hangar-latency-{name}-{}", std::process::id()));
    let traced = hangar_core::latency::on();
    let mut scratch = Scratch { root: root.clone(), daemon: None, keep: traced };
    let (profile, folder, home) = (root.join("profile"), root.join("work"), root.join("home"));
    for dir in [profile.join("config"), folder.clone(), home.clone()] {
        std::fs::create_dir_all(dir).unwrap();
    }
    // The daemon appends a resume flag and a fallback to the command, so it is a script.
    let script = root.join("spin.pl");
    std::fs::write(&script, SPINNER).unwrap();
    let script = script.display().to_string().replace('\\', "/");
    let spin = format!("(perl {script} &)");
    let command = match (load.typed_prints, load.others > 0) {
        (true, true) => spin,
        (true, false) => format!("[ \"$HANGAR_PANE_ID\" = s0 ] && {spin}"),
        (false, true) => format!("[ \"$HANGAR_PANE_ID\" != s0 ] && {spin}"),
        (false, false) => "true".to_string(),
    };
    let start = root.join("start.sh");
    std::fs::write(&start, format!("{command}\n")).unwrap();
    let command = format!("bash {}", start.display().to_string().replace('\\', "/"));
    let panes: Vec<_> = (0..sessions)
        .map(|i| serde_json::json!({"id": format!("s{i}"), "cwd": folder, "name": format!("s{i}")}))
        .collect();
    let config = serde_json::json!({
        "repos": [],
        "workspaces_dir": root.join("workspaces"),
        "command": command,
        "chats_dir": root.join("chats"),
        "phone": {"enabled": false},
        "panes": panes,
    });
    std::fs::write(profile.join("config/config.json"), config.to_string()).unwrap();
    let log = std::fs::File::create(root.join("hangard.log")).unwrap();
    let daemon = Command::new(hangard())
        .arg("--profile")
        .arg(&profile)
        .env("HOME", &home)
        .env("HANGAR_NO_CLAUDE_TRUST", "1")
        .stdout(Stdio::null())
        .stderr(log)
        .spawn()
        .unwrap();
    scratch.daemon = Some(daemon);
    let user = std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_default();
    let endpoint = Endpoint::for_state(&profile.join("state"), false, &user);
    let options = Options { client: "latency".into(), window: true };
    let (client, rx) = Client::start(endpoint, options, || ()).unwrap();
    event(&rx, "the connection", |e| matches!(e, Event::Connected { .. }));

    let (changed, redrawn) = channel::<()>();
    let mut screens = Vec::new();
    for i in 0..sessions {
        let tell = changed.clone();
        let notify: hangar_client::Notify = Box::new(move |notice| {
            if matches!(notice, Notice::Redraw) {
                let _ = tell.send(());
            }
        });
        let id = format!("s{i}");
        // Only the first one's changes are waited on; the rest load the daemon and the client.
        let screen = client.attach(&id, 100, ROWS, (i == 0).then_some(notify));
        client.wake(&id);
        screens.push(screen);
    }
    let target = screens[0].clone();
    let typed_row = || {
        let row = target.cursor_row();
        target.text_between(row, row, true).matches('x').count()
    };
    // The prompt is up once the cursor row has text and stays put for a second.
    let until = Instant::now() + WAIT;
    let mut last = (String::new(), Instant::now());
    loop {
        for event in rx.try_iter() {
            if let Event::Done { ok: false, message, .. } = event {
                panic!("the daemon refused: {message}");
            }
        }
        assert!(Instant::now() < until, "no prompt; the screen: {:?}", target.text());
        std::thread::sleep(Duration::from_millis(100));
        let row = target.cursor_row();
        let text = target.text_between(row, row, true);
        if text.trim().is_empty() || text != last.0 {
            last = (text, Instant::now());
        } else if last.1.elapsed() > Duration::from_secs(1) {
            break;
        }
    }

    let mut took = Vec::new();
    for key in 0..KEYS {
        if key % 20 == 0 {
            client.input("s0", b"\x15");
            let until = Instant::now() + WAIT;
            while typed_row() != 0 {
                assert!(Instant::now() < until, "the line was never cleared");
                std::thread::sleep(Duration::from_millis(5));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let before = typed_row();
        while redrawn.try_recv().is_ok() {}
        let sent = Instant::now();
        client.input("s0", b"x");
        loop {
            assert!(sent.elapsed() < WAIT, "key {key} never came back");
            // Output wakes the wait; the grid is also read every millisecond, since a
            // change can come without a redraw notice of its own.
            let _ = redrawn.recv_timeout(Duration::from_millis(1));
            // As the window does when it reads the grid for a frame, so the next output
            // notifies again.
            target.session().frame_started();
            if typed_row() > before {
                break;
            }
        }
        let echo = sent.elapsed();
        if echo > Duration::from_millis(200) {
            eprintln!("{name}: key {key} took {echo:?}");
        }
        took.push(echo);
        // A typist's pace, never in step with the spinner's frames.
        std::thread::sleep(Duration::from_millis(60 + (key as u64 * 37) % 50));
    }
    client.stop();
    if traced {
        eprintln!("{name}: the daemon's timings are in {}", root.join("hangard.log").display());
    }
    took
}

fn report(name: &str, mut took: Vec<Duration>) {
    took.sort();
    let at = |q: f64| took[((took.len() - 1) as f64 * q).round() as usize].as_secs_f64() * 1e3;
    eprintln!(
        "{name}: key to echo over {} keys: p50 {:.1} ms, p90 {:.1} ms, p99 {:.1} ms, max {:.1} ms",
        took.len(),
        at(0.5),
        at(0.9),
        at(0.99),
        at(1.0)
    );
}

#[test]
#[ignore = "a measurement: run it alone with --ignored --nocapture"]
fn key_to_echo_idle_and_while_sessions_print() {
    let idle = Load { typed_prints: false, others: 0 };
    let others = Load { typed_prints: false, others: 7 };
    let typed = Load { typed_prints: true, others: 0 };
    let both = Load { typed_prints: true, others: 7 };
    report("idle", measure("idle", idle));
    report("7 other sessions printing", measure("others", others));
    report("the typed session printing", measure("typed", typed));
    report("all 8 printing", measure("both", both));
}
