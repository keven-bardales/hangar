//! A stand-in for an agent at work: the same bytes on every run, no tokens spent.
//!
//! Twenty times a second it appends to an answer, as streamed text does, and redraws a twelve
//! line block under it, as Claude Code redraws its spinner, box and status. Each line read from
//! stdin is answered with a window title, which is how the benchmark times a key.

use std::io::{self, BufRead, Write};
use std::sync::mpsc;
use std::time::Duration;

const WORDS: [&str; 10] =
    ["let", "terminal", "función", "draws", "→", "ñandú", "Result<()>", "ok", "await", "├──"];

pub fn frame(n: u32, out: &mut String) {
    use std::fmt::Write;
    let mut seed = n.wrapping_mul(2654435761).wrapping_add(17);
    let mut next = |limit: u32| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 16) % limit
    };
    out.push_str("\x1b[?2026h");
    if n > 0 {
        out.push_str("\x1b[12A\r\x1b[J");
    }
    for _ in 0..next(3) {
        for _ in 0..6 + next(5) {
            let color = 1 + next(230);
            let word = WORDS[next(WORDS.len() as u32) as usize];
            let _ = write!(out, "\x1b[38;5;{color}m{word}\x1b[0m ");
        }
        out.push_str("\r\n");
    }
    let spin = ['✻', '✽', '✶', '✳'][n as usize % 4];
    let _ = write!(out, "\x1b[1;38;2;215;119;87m{spin} Working… ({}s)\x1b[0m\r\n", n / 20);
    let _ = write!(out, "\x1b[2m  tokens {}\x1b[0m\r\n╭", n * 37);
    out.push_str(&"─".repeat(50));
    out.push_str("╮\r\n");
    for line in 0..7 {
        let _ = write!(out, "│ \x1b[3{}m{:>3}\x1b[0m step {:<38} │\r\n", line + 1, line, n + line);
    }
    out.push('╰');
    out.push_str(&"─".repeat(50));
    out.push_str("╯\r\n\x1b[7m status \x1b[0m ready\r\n\x1b[?2026l");
}

pub fn run() {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in io::stdin().lock().lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let mut n = 0;
    let mut out = String::new();
    loop {
        out.clear();
        frame(n, &mut out);
        let mut stdout = io::stdout().lock();
        if stdout.write_all(out.as_bytes()).and_then(|()| stdout.flush()).is_err() {
            return;
        }
        drop(stdout);
        n += 1;
        let until = std::time::Instant::now() + Duration::from_millis(50);
        while let Some(left) = until.checked_duration_since(std::time::Instant::now()) {
            match rx.recv_timeout(left) {
                Ok(line) => {
                    let mut stdout = io::stdout().lock();
                    let ok = write!(stdout, "\x1b]2;echo {}\x07", line.trim());
                    if ok.and_then(|()| stdout.flush()).is_err() {
                        return;
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => std::thread::sleep(left),
                Err(mpsc::RecvTimeoutError::Timeout) => break,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_load_is_the_same_on_every_run() {
        let (mut a, mut b) = (String::new(), String::new());
        for n in 0..50 {
            frame(n, &mut a);
            frame(n, &mut b);
        }
        assert_eq!(a, b);
    }
}
