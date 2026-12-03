//! `hangar runs [--json]`: the heavy commands agents run through the machine's queue, as the
//! window's "Corridas" shows them, so an agent can answer "what is running" itself.

use hangar_core::ids::now_ms;
use hangar_core::runs::system::{self, Cpu, Probe};
use hangar_core::runs::{self, RunsReport, Tracker, format_mb};
use std::time::Duration;

/// How long the daemon has to answer.
const WAIT: Duration = Duration::from_secs(5);
/// How many characters of a command the table shows.
const COMMAND_CHARS: usize = 60;

pub fn run(args: &[String]) -> u8 {
    let json = args.iter().any(|a| a == "--json");
    if let Some(other) = args.iter().find(|a| *a != "--json") {
        eprintln!("unknown option: {other}\nusage: hangar runs [--json]");
        return 2;
    }
    let report = match hangar_client::runs(&hangar_client::endpoint(), WAIT) {
        Ok(report) => report,
        Err(e) => {
            eprintln!(
                "hangard no contestó ({e}): muestro solo la cola de la máquina, sin las \
                 terminadas ni los nombres de las sesiones."
            );
            from_folder()
        }
    };
    if json {
        match serde_json::to_string_pretty(&report) {
            Ok(text) => println!("{text}"),
            Err(e) => {
                eprintln!("could not write the runs as JSON: {e}");
                return 1;
            }
        }
        return 0;
    }
    print!("{}", table(&report, now_ms()));
    0
}

/// The queue as the folder holds it now, measured, for when no daemon answers.
fn from_folder() -> RunsReport {
    let now = now_ms();
    let probe = Probe::take();
    let queue = runs::read_queue(&runs::queue_dir(), now, &|pid| probe.alive(pid));
    let mut tracker = Tracker::default();
    tracker.observe(&queue, now);
    tracker.measure(&|pid| probe.tree_mb(pid));
    tracker.report(now, system::machine(&mut Cpu::default()))
}

fn shortened(command: &str) -> String {
    let line = command.lines().next().unwrap_or_default();
    match line.char_indices().nth(COMMAND_CHARS) {
        Some((at, _)) => format!("{}…", &line[..at]),
        None => line.to_string(),
    }
}

/// The report as text: the machine first, then one row per run.
pub fn table(report: &RunsReport, now: u64) -> String {
    let mut out = String::new();
    if let Some(m) = report.machine {
        let cpu = m.cpu_percent.map(|c| format!(" · procesador {c} %")).unwrap_or_default();
        out.push_str(&format!(
            "Memoria {} de {}{cpu}\n",
            format_mb(m.used_mb()),
            format_mb(m.total_mb)
        ));
    }
    if report.runs.is_empty() {
        out.push_str("Sin corridas.\n");
        return out;
    }
    out.push_str(&format!("Ahora: {}\n\n", report.summary()));
    let rows: Vec<[String; 5]> = report
        .runs
        .iter()
        .map(|r| {
            let session = match (&r.session, &r.pane) {
                (Some(s), _) => format!("{} ({})", s.title, s.id),
                (None, Some(pane)) => format!("{} ({pane})", r.who()),
                (None, None) => r.who(),
            };
            [r.state_text(), r.time_text(now), r.memory_text(), session, shortened(&r.command)]
        })
        .collect();
    let heads = ["ESTADO", "TIEMPO", "MEMORIA", "SESIÓN", "COMANDO"];
    let widths: Vec<usize> = (0..heads.len())
        .map(|c| {
            rows.iter()
                .map(|r| r[c].chars().count())
                .chain([heads[c].chars().count()])
                .max()
                .unwrap_or(0)
        })
        .collect();
    let line = |cells: &[&str]| {
        let mut text = String::new();
        for (c, cell) in cells.iter().enumerate() {
            if c + 1 == cells.len() {
                text.push_str(cell);
            } else {
                let pad = widths[c] - cell.chars().count();
                text.push_str(cell);
                text.push_str(&" ".repeat(pad + 2));
            }
        }
        text.trim_end().to_string() + "\n"
    };
    out.push_str(&line(&heads));
    for row in &rows {
        out.push_str(&line(&row.iter().map(String::as_str).collect::<Vec<_>>()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use hangar_core::runs::{Machine, Run, RunSession, RunState};

    #[test]
    fn the_table_lists_the_machine_and_each_run_in_aligned_columns() {
        let running = Run {
            id: "1".into(),
            state: RunState::Running,
            command: "cargo test -p hangar-core".into(),
            pane: Some("p1".into()),
            session: Some(RunSession {
                id: "p1".into(),
                title: "Login".into(),
                folder: "w".into(),
            }),
            started_ms: Some(1_000),
            memory_mb: Some(2_150),
            ..Run::default()
        };
        let queued = Run {
            id: "2".into(),
            state: RunState::Queued,
            position: Some(1),
            command: "ng build".into(),
            cwd: Some("/home/k/web".into()),
            queued_ms: Some(31_000),
            estimate_mb: Some(8_192),
            ..Run::default()
        };
        let machine = Machine { total_mb: 16_384, available_mb: 6_144, cpu_percent: Some(42) };
        let report = RunsReport { runs: vec![running, queued], machine: Some(machine), at_ms: 0 };
        let text = table(&report, 61_000);
        let expected = [
            "Memoria 10,0 GB de 16,0 GB · procesador 42 %",
            "Ahora: 1 corriendo · 1 en cola · 2,1 GB",
            "",
            "ESTADO      TIEMPO           MEMORIA           SESIÓN      COMANDO",
            "corriendo   corre 1 min 0 s  2,1 GB            Login (p1)  cargo test -p hangar-core",
            "en cola #1  espera 30 s      8,0 GB estimados  web         ng build",
            "",
        ];
        assert_eq!(text, expected.join("\n"));
    }

    #[test]
    fn no_runs_says_so() {
        assert_eq!(table(&RunsReport::default(), 0), "Sin corridas.\n");
    }
}
