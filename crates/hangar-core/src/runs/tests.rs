use super::*;

/// A queue folder of its own under the system's temp folder, removed when dropped.
struct Folder(PathBuf);

impl Folder {
    fn new(tag: &str) -> Folder {
        let dir = std::env::temp_dir().join(format!("hangar-runs-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("tickets")).unwrap();
        Folder(dir)
    }

    fn ticket(&self, since: u64, queue_pid: u32, body: &str) -> &Folder {
        let name = format!("{since:015}-{queue_pid}.json");
        std::fs::write(self.0.join("tickets").join(name), body).unwrap();
        self
    }

    fn slot(&self, body: &str) -> &Folder {
        std::fs::write(self.0.join("slot.json"), body).unwrap();
        self
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const NOW: u64 = 1_796_254_100_000;

fn everyone_alive(_: u32) -> bool {
    true
}

#[test]
fn the_new_format_is_read_with_every_field() {
    let folder = Folder::new("new");
    folder.ticket(
        NOW - 5_000,
        700,
        r#"{"pid":41,"command":"cargo test -p hangar-core","kind":"cargo-test","mb":2048,
            "cwd":"C:/code/hangar","pane":"p1","queuePid":700,"since":1796254095000}"#,
    );
    folder.slot(
        r#"{"pid":40,"command":"ng build","kind":"ng-build","mb":8192,"cwd":"/w","pane":"p2",
            "since":1796254090000}"#,
    );
    let queue = read_queue(&folder.0, NOW, &everyone_alive);
    let slot = queue.slot.unwrap();
    assert_eq!(slot.pid, Some(40));
    assert_eq!(slot.command, "ng build");
    assert_eq!(slot.mb, Some(8192));
    assert_eq!(slot.since_ms, Some(1_796_254_090_000));
    assert_eq!(queue.tickets.len(), 1);
    let ticket = &queue.tickets[0];
    assert_eq!(ticket.queue_pid, 700);
    assert_eq!(ticket.queued_ms, NOW - 5_000);
    assert_eq!(ticket.request.pid, Some(41));
    assert_eq!(ticket.request.kind.as_deref(), Some("cargo-test"));
    assert_eq!(ticket.request.pane.as_deref(), Some("p1"));
}

#[test]
fn old_empty_tickets_and_old_slots_keep_what_the_name_and_fields_say() {
    let folder = Folder::new("old");
    folder.ticket(NOW - 9_000, 701, "").ticket(NOW - 1_000, 702, "{}");
    folder.slot(r#"{"pid":42,"command":"npm install","since":1796254000000}"#);
    let queue = read_queue(&folder.0, NOW, &everyone_alive);
    assert_eq!(queue.tickets.len(), 2);
    assert_eq!(queue.tickets[0].queue_pid, 701, "the oldest ticket is first");
    assert_eq!(queue.tickets[0].request, Request::default());
    let slot = queue.slot.unwrap();
    assert_eq!(slot.command, "npm install");
    assert_eq!((slot.kind, slot.mb, slot.pane), (None, None, None));
}

#[test]
fn stale_entries_are_left_out_and_never_deleted() {
    let folder = Folder::new("stale");
    folder.ticket(NOW - 1_000, 800, "{}").ticket(NOW - 2_000, 801, "{}").ticket(
        NOW - MAX_TICKET_MS - 1,
        802,
        "{}",
    );
    std::fs::write(folder.0.join("tickets").join("not-a-ticket.json"), "{}").unwrap();
    folder.slot(r#"{"pid":43,"command":"cargo build","since":1796254000000}"#);
    let alive = |pid: u32| pid != 801 && pid != 43;
    let queue = read_queue(&folder.0, NOW, &alive);
    assert_eq!(queue.tickets.iter().map(|t| t.queue_pid).collect::<Vec<_>>(), vec![800]);
    assert_eq!(queue.slot, None, "a slot whose shell is gone runs nothing");
    assert_eq!(std::fs::read_dir(folder.0.join("tickets")).unwrap().count(), 4);
    assert!(folder.0.join("slot.json").exists());
}

#[test]
fn a_missing_folder_or_a_half_written_slot_is_an_empty_queue() {
    let folder = Folder::new("missing");
    let gone = folder.0.join("nothing-here");
    assert!(read_queue(&gone, NOW, &everyone_alive).is_empty());
    assert!(!has_entries(&gone));
    assert!(!has_entries(&folder.0));
    folder.slot("");
    assert!(read_queue(&folder.0, NOW, &everyone_alive).is_empty());
    assert!(has_entries(&folder.0));
}

fn ticket(since: u64, queue_pid: u32, pid: Option<u32>, command: &str) -> Ticket {
    Ticket {
        name: format!("{since:015}-{queue_pid}"),
        queued_ms: since,
        queue_pid,
        request: Request {
            pid,
            command: command.into(),
            pane: Some("p1".into()),
            mb: Some(2048),
            ..Request::default()
        },
    }
}

fn slot(pid: u32, since: u64, command: &str) -> Request {
    Request { pid: Some(pid), command: command.into(), since_ms: Some(since), ..Request::default() }
}

#[test]
fn a_run_goes_from_queued_to_running_to_finished() {
    let mut tracker = Tracker::default();
    let first = ticket(NOW, 900, Some(50), "cargo test");
    let second = ticket(NOW + 10, 901, Some(51), "cargo clippy");
    let other = slot(60, NOW - 100, "ng build");

    let queue = Queue { slot: Some(other.clone()), tickets: vec![first.clone(), second.clone()] };
    assert!(tracker.observe(&queue, NOW + 1_000).is_empty());
    let report = tracker.report(NOW + 1_000, None);
    let states: Vec<_> =
        report.runs.iter().map(|r| (r.command.as_str(), r.state, r.position)).collect();
    assert_eq!(
        states,
        vec![
            ("ng build", RunState::Running, None),
            ("cargo test", RunState::Queued, Some(1)),
            ("cargo clippy", RunState::Queued, Some(2)),
        ]
    );

    // The build ended: the first in line waits for memory until it takes the slot.
    let queue = Queue { slot: None, tickets: vec![first.clone(), second.clone()] };
    let ended = tracker.observe(&queue, NOW + 2_000);
    assert_eq!(ended.len(), 1);
    assert_eq!(ended[0].state, RunState::Finished);
    assert_eq!(ended[0].ended_ms, Some(NOW + 2_000));
    assert_eq!(tracker.active()[0].state, RunState::WaitingMemory);

    // It takes the slot while its ticket is still on disk, then the ticket goes.
    let queue = Queue {
        slot: Some(slot(50, NOW + 3_000, "cargo test")),
        tickets: vec![first, second.clone()],
    };
    tracker.observe(&queue, NOW + 3_000);
    let queue = Queue { slot: Some(slot(50, NOW + 3_000, "cargo test")), tickets: vec![second] };
    assert!(tracker.observe(&queue, NOW + 4_000).is_empty());
    let running = &tracker.active()[0];
    assert_eq!(running.state, RunState::Running);
    assert_eq!(running.queued_ms, Some(NOW));
    assert_eq!(running.started_ms, Some(NOW + 3_000));
    assert_eq!(running.waited_ms(NOW + 9_000), Some(3_000));
    assert_eq!(running.ran_ms(NOW + 9_000), Some(6_000));
    assert_eq!(tracker.active()[1].position, Some(1));
    assert_eq!(tracker.active()[1].state, RunState::Queued, "something runs ahead of it");
}

#[test]
fn an_empty_ticket_is_followed_into_the_slot_its_shell_takes() {
    let mut tracker = Tracker::default();
    let empty = Ticket {
        name: format!("{NOW:015}-902"),
        queued_ms: NOW,
        queue_pid: 902,
        request: Request::default(),
    };
    tracker.observe(&Queue { slot: None, tickets: vec![empty] }, NOW + 500);
    let ended = tracker.observe(
        &Queue { slot: Some(slot(52, NOW + 900, "pnpm build")), tickets: vec![] },
        NOW + 1_000,
    );
    assert!(ended.is_empty(), "the ticket became the running command");
    let run = &tracker.active()[0];
    assert_eq!(run.command, "pnpm build");
    assert_eq!(run.queued_ms, Some(NOW));
}

#[test]
fn a_ticket_that_leaves_without_running_is_kept_as_left() {
    let mut tracker = Tracker::default();
    tracker.observe(&Queue { slot: None, tickets: vec![ticket(NOW, 903, Some(53), "jest")] }, NOW);
    let ended = tracker.observe(&Queue::default(), NOW + 900_000);
    assert_eq!(ended[0].state, RunState::Left);
    assert_eq!(ended[0].waited_ms(NOW + 999_999), Some(900_000));
    assert_eq!(ended[0].ran_ms(NOW + 999_999), None);
    assert!(!tracker.busy());
}

#[test]
fn memory_is_measured_while_running_and_the_peak_kept() {
    let mut tracker = Tracker::default();
    let running = Queue {
        slot: Some(slot(54, NOW, "cargo test")),
        tickets: vec![ticket(NOW, 904, Some(55), "x")],
    };
    tracker.observe(&running, NOW);
    let readings = [Some(900), Some(2_500), Some(1_200)];
    for reading in readings {
        assert!(tracker.measure(&|pid| (pid == 54).then_some(reading).flatten()));
    }
    let by = |runs: &[Run], command: &str| {
        runs.iter().find(|r| r.command == command).cloned().expect("the run is there")
    };
    let run = by(tracker.active(), "cargo test");
    assert_eq!((run.memory_mb, run.peak_mb), (Some(1_200), Some(2_500)));
    assert_eq!(by(tracker.active(), "x").memory_mb, None, "a queued command is not measured");
    let ended = tracker.observe(&Queue::default(), NOW + 60_000);
    let run = by(&ended, "cargo test");
    assert_eq!((run.memory_mb, run.peak_mb), (None, Some(2_500)));
}

#[test]
fn runs_name_the_session_of_their_pane() {
    let mut tracker = Tracker::default();
    tracker.observe(&Queue { slot: None, tickets: vec![ticket(NOW, 905, Some(56), "x")] }, NOW);
    let mut other = ticket(NOW + 1, 906, Some(57), "y");
    other.request.pane = Some("nobody".into());
    tracker
        .observe(&Queue { slot: None, tickets: vec![ticket(NOW, 905, Some(56), "x"), other] }, NOW);
    let sessions =
        vec![RunSession { id: "p1".into(), title: "Arreglar login".into(), folder: "web".into() }];
    tracker.attach_sessions(&sessions);
    assert_eq!(
        tracker.active()[0].session.as_ref().map(|s| s.title.as_str()),
        Some("Arreglar login")
    );
    assert_eq!(tracker.active()[1].session, None);
}

#[test]
fn history_keeps_the_newest_fifty_across_a_restart() {
    let folder = Folder::new("history");
    let path = folder.0.join("state").join(HISTORY_FILE);
    let mut tracker = Tracker::default();
    for n in 0..(KEEP_FINISHED as u64 + 7) {
        let t = ticket(NOW + n, 1_000 + n as u32, Some(2_000 + n as u32), &format!("run {n}"));
        tracker.observe(&Queue { slot: None, tickets: vec![t] }, NOW + n);
        tracker.observe(&Queue::default(), NOW + n);
    }
    assert_eq!(tracker.finished().count(), KEEP_FINISHED);
    save_history(&path, tracker.finished()).unwrap();
    let loaded = load_history(&path);
    assert_eq!(loaded.len(), KEEP_FINISHED);
    assert_eq!(loaded[0].command, format!("run {}", KEEP_FINISHED + 6), "newest first");
    let restarted = Tracker::new(loaded);
    assert_eq!(restarted.report(NOW, None).runs.len(), KEEP_FINISHED);
    std::fs::write(&path, "not json").unwrap();
    assert!(load_history(&path).is_empty());
}

#[test]
fn sizes_durations_and_the_summary_read_as_people_say_them() {
    assert_eq!(format_mb(850), "850 MB");
    assert_eq!(format_mb(6_246), "6,1 GB");
    assert_eq!(format_mb(1_024), "1,0 GB");
    assert_eq!(format_duration(8_400), "8 s");
    assert_eq!(format_duration(192_000), "3 min 12 s");
    assert_eq!(format_duration(3_900_000), "1 h 05 min");
    let mut tracker = Tracker::default();
    let queue = Queue {
        slot: Some(slot(58, NOW, "cargo test")),
        tickets: vec![ticket(NOW, 907, Some(59), "a"), ticket(NOW + 1, 908, Some(61), "b")],
    };
    tracker.observe(&queue, NOW);
    tracker.measure(&|_| Some(6_246));
    let report = tracker.report(NOW, None);
    assert_eq!(report.summary(), "1 corriendo · 2 en cola · 6,1 GB");
    assert_eq!(RunsReport::default().summary(), "Sin corridas");
}

#[test]
fn the_report_survives_json_for_agents() {
    let mut tracker = Tracker::default();
    tracker.observe(&Queue { slot: Some(slot(62, NOW, "cargo test")), tickets: vec![] }, NOW);
    let report = tracker.report(
        NOW,
        Some(Machine { total_mb: 16_000, available_mb: 6_000, cpu_percent: Some(40) }),
    );
    let json = serde_json::to_value(&report).unwrap();
    assert_eq!(json["runs"][0]["state"], "running");
    assert_eq!(json["machine"]["cpu_percent"], 40);
    let back: RunsReport = serde_json::from_value(json).unwrap();
    assert_eq!(back, report);
}

#[test]
fn a_row_says_its_state_times_memory_and_who_ran_it() {
    let mut run = Run {
        state: RunState::Queued,
        position: Some(2),
        queued_ms: Some(NOW),
        estimate_mb: Some(2_048),
        cwd: Some(r"C:\code\hangar-runs\".into()),
        ..Run::default()
    };
    assert_eq!(run.state_text(), "en cola #2");
    assert_eq!(run.time_text(NOW + 62_000), "espera 1 min 2 s");
    assert_eq!(run.memory_text(), "2,0 GB estimados");
    assert_eq!(run.who(), "hangar-runs");
    run.state = RunState::Running;
    run.position = None;
    run.started_ms = Some(NOW + 62_000);
    run.memory_mb = Some(2_150);
    run.peak_mb = Some(2_560);
    assert_eq!(run.time_text(NOW + 242_000), "esperó 1 min 2 s · corre 3 min 0 s");
    assert_eq!(run.memory_text(), "2,1 GB · pico 2,5 GB de 2,0 GB estimados");
    run.state = RunState::Finished;
    run.ended_ms = Some(NOW + 122_000);
    run.memory_mb = None;
    run.estimate_mb = None;
    assert_eq!(run.state_text(), "terminó");
    assert_eq!(run.time_text(NOW + 999_000), "esperó 1 min 2 s · duró 1 min 0 s");
    assert_eq!(run.memory_text(), "pico 2,5 GB");
    run.session = Some(RunSession { id: "p".into(), title: "Login".into(), folder: "w".into() });
    assert_eq!(run.who(), "Login");
}
