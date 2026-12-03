//! Before and after numbers for the conversation view, on copies of real transcripts.
//!
//! `cargo run --release -p hangar-chat --example bench -- <dir>` reads every `*.jsonl` in
//! `<dir>`, which must be a scratch copy: it writes a `.grow` file beside each one to replay
//! the agent writing. "Before" is what `src/chatview.rs` does today: `chat::read(path, 80)` on
//! every change, and its signature comparison to decide which turn widgets to rebuild.
//! "After" is `hangar_chat::Follower`.

use hangar_chat::{Conversation, Follower};
use hangar_core::chat::{self, Step, Turn};
use std::alloc::{GlobalAlloc, Layout, System};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// The turns the GTK view holds today.
const TURNS: usize = 80;

/// How many transcript lines are replayed as the agent writing.
const REPLAYED: usize = 400;

struct Counting;

static NOW: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

// SAFETY: forwards to the system allocator unchanged and only counts sizes.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: same contract as the caller's.
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            let now = NOW.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
            PEAK.fetch_max(now, Ordering::Relaxed);
        }
        ptr
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: same contract as the caller's.
        unsafe { System.dealloc(ptr, layout) };
        NOW.fetch_sub(layout.size(), Ordering::Relaxed);
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// Runs `work`, returning its result, its time and the most memory it held at once.
fn measure<T>(work: impl FnOnce() -> T) -> (T, Duration, usize) {
    let base = NOW.load(Ordering::Relaxed);
    PEAK.store(base, Ordering::Relaxed);
    let started = Instant::now();
    let out = work();
    let took = started.elapsed();
    (out, took, PEAK.load(Ordering::Relaxed).saturating_sub(base))
}

fn mb(bytes: usize) -> String {
    format!("{:.1} MB", bytes as f64 / 1_048_576.0)
}

fn ms(took: Duration) -> String {
    format!("{:.2} ms", took.as_secs_f64() * 1000.0)
}

/// `src/chatview.rs`'s `mark`, which decides whether a drawn turn is still the same turn.
fn mark(at: usize, turn: &Turn) -> String {
    let steps: Vec<String> = turn
        .steps
        .iter()
        .map(|step| match step {
            Step::Thinking(thought) => thought.len().to_string(),
            Step::Tool(tool) => format!("{}.{}", tool.input.len(), tool.result.len()),
        })
        .collect();
    format!("{at}|{}|{}|{}", turn.at, turn.text.len(), steps.join(","))
}

/// How many turn widgets `ChatView::apply` would rebuild going from `drawn` to `fresh`.
fn rebuilt(drawn: &[String], fresh: &[String]) -> usize {
    let keep = fresh.iter().zip(drawn).take_while(|(fresh, drawn)| fresh == drawn).count();
    match keep == fresh.len() && keep == drawn.len() {
        true => 0,
        false => fresh.len() - keep,
    }
}

fn marks(turns: &[Turn]) -> Vec<String> {
    turns.iter().enumerate().map(|(at, turn)| mark(at, turn)).collect()
}

fn main() -> std::io::Result<()> {
    let Some(dir) = std::env::args().nth(1).map(PathBuf::from) else {
        eprintln!("usage: bench <scratch dir with *.jsonl copies>");
        std::process::exit(2);
    };
    let mut files: Vec<PathBuf> = fs::read_dir(&dir)?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "jsonl"))
        .collect();
    files.sort_by_key(|path| fs::metadata(path).map(|meta| meta.len()).unwrap_or(0));
    for file in files {
        bench(&file, &dir)?;
    }
    Ok(())
}

fn bench(file: &Path, dir: &Path) -> std::io::Result<()> {
    let size = fs::metadata(file)?.len();
    println!("\n## {} ({})", file.display(), mb(size as usize));

    // Opening the view at the end.
    let (before, took, peak) = measure(|| chat::read(file, TURNS));
    let before = before?;
    println!(
        "open, before: chat::read(80)        {:>10} peak {:>9}  {} turns",
        ms(took),
        mb(peak),
        before.len()
    );
    let (after, took, peak) = measure(|| Follower::open(file, dir, TURNS, 400));
    let (mut follower, update) = after?;
    println!(
        "open, after:  Follower::open(80)    {:>10} peak {:>9}  {} turns",
        ms(took),
        mb(peak),
        update.appended.len()
    );
    let tail: Vec<Turn> = update.appended.iter().map(|view| view.turn.clone()).collect();
    let same = tail.len() >= before.len() && tail[tail.len() - before.len()..] == before[..];
    println!("              same last 80 turns as before: {same}");

    // A tick where nothing was written.
    let (_, took, _) = measure(|| follower.poll());
    println!("idle poll, after                    {:>10}", ms(took));

    // Paging back one screen of history.
    let (page, took, peak) = measure(|| follower.older(80));
    println!(
        "older(80), after                    {:>10} peak {:>9}  {} turns",
        ms(took),
        mb(peak),
        page?.prepended.len()
    );

    // The whole history, for search over everything and for parity.
    let text = fs::read_to_string(file)?;
    let (whole, took, peak) = measure(|| chat::parse(&text));
    println!(
        "whole file, before: chat::parse     {:>10} peak {:>9}  {} turns",
        ms(took),
        mb(peak),
        whole.len()
    );
    let (convo, took, peak) = measure(|| Conversation::parse(&text));
    println!(
        "whole file, after:  Conversation    {:>10} peak {:>9}  {} turns",
        ms(took),
        mb(peak),
        convo.len()
    );
    let turns = convo.turns();
    println!("              identical turns: {}", turns == whole);
    if let Some(at) = turns.iter().zip(&whole).position(|(new, old)| new != old) {
        println!("              first difference at turn {at}:");
        println!("                after:  {:.300}", format!("{:?}", turns[at]));
        println!("                before: {:.300}", format!("{:?}", whole[at]));
    }
    drop((text, whole, convo, turns));

    // Where chat::read's time goes: the same read again, and the parse of that tail alone.
    let (_, took, _) = measure(|| chat::read(file, TURNS));
    println!("open, before, second run            {:>10}", ms(took));
    let tail_text = {
        let bytes = fs::read(file)?;
        let from = bytes.len().saturating_sub(2 * 1024 * 1024);
        String::from_utf8_lossy(&bytes[from..]).into_owned()
    };
    let (parsed, took, _) = measure(|| chat::parse(&tail_text));
    println!("chat::parse of the last 2 MB only   {:>10}  {} turns", ms(took), parsed.len());

    replay(file, dir)
}

/// Cuts the file `REPLAYED` lines before its end, then appends them back one at a time, as
/// the agent writing would. Each reader replays on its own copy: on Windows the first open
/// after a write pays for the antivirus scan, and measuring both on one copy would charge
/// that to whichever ran first.
fn replay(file: &Path, dir: &Path) -> std::io::Result<()> {
    let ends: Vec<u64> = {
        let mut ends = Vec::new();
        let mut at = 0u64;
        let mut reader = BufReader::new(fs::File::open(file)?);
        let mut line = Vec::new();
        while reader.read_until(b'\n', &mut line)? > 0 {
            at += line.len() as u64;
            ends.push(at);
            line.clear();
        }
        ends
    };
    let cut_line = ends.len().saturating_sub(REPLAYED + 1);
    let cut = ends.get(cut_line).copied().unwrap_or(0) as usize;
    let bytes = fs::read(file)?;
    let name = file.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let appended: Vec<&[u8]> = ends
        .iter()
        .skip(cut_line)
        .zip(ends.iter().skip(cut_line + 1))
        .map(|(from, to)| &bytes[*from as usize..*to as usize])
        .collect();
    let lines = appended.len().max(1) as u32;
    println!("replay of {} appended lines, each reader on its own copy:", appended.len());

    // Before: what ChatView does on every change.
    let grow = dir.join(format!("{name}.before"));
    fs::write(&grow, &bytes[..cut])?;
    let mut drawn = marks(&chat::read(&grow, TURNS)?);
    let (mut total, mut peak_most, mut widgets, mut warm) = (Duration::ZERO, 0, 0, Duration::ZERO);
    let mut out = fs::OpenOptions::new().append(true).open(&grow)?;
    for line in &appended {
        out.write_all(line)?;
        out.flush()?;
        let (turns, took, peak) = measure(|| chat::read(&grow, TURNS));
        total += took;
        peak_most = peak_most.max(peak);
        let fresh = marks(&turns?);
        widgets += rebuilt(&drawn, &fresh);
        drawn = fresh;
        // The same read again with nothing written in between: the cost without the scan.
        let (_, took, _) = measure(|| chat::read(&grow, TURNS));
        warm += took;
    }
    drop(out);
    fs::remove_file(&grow)?;
    println!(
        "  per line, before: chat::read(80)  {:>10} peak {:>9}  {widgets} turn widgets rebuilt",
        ms(total / lines),
        mb(peak_most)
    );
    println!("            the same read again      {:>10}", ms(warm / lines));

    // After: the follower, on a fresh copy.
    let grow = dir.join(format!("{name}.after"));
    fs::write(&grow, &bytes[..cut])?;
    let (mut follower, _) = Follower::open(&grow, dir, TURNS, 400)?;
    let (mut total, mut peak_most, mut widgets) = (Duration::ZERO, 0, 0);
    let mut out = fs::OpenOptions::new().append(true).open(&grow)?;
    for line in &appended {
        out.write_all(line)?;
        out.flush()?;
        let (update, took, peak) = measure(|| follower.poll());
        total += took;
        peak_most = peak_most.max(peak);
        let update = update?;
        widgets += update.appended.len() + update.updated.len() + update.prepended.len();
    }
    drop((out, follower));
    fs::remove_file(&grow)?;
    println!(
        "  per line, after:  Follower::poll  {:>10} peak {:>9}  {widgets} turn widgets built",
        ms(total / lines),
        mb(peak_most)
    );
    Ok(())
}
