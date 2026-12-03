//! Keeps a wgpu validation error from closing the window in a release build. wgpu's default
//! handler panics on any error it was not asked to catch; iced does not hand the device to
//! the program, but it does hand it to a shader widget's pipeline when it is first drawn, so
//! an empty shader widget in the window's last layer installs a handler that logs the error
//! and goes on. One bad frame is then a frame not drawn. Errors that keep coming are a broken
//! window, not a bad frame: past [`BURST`] within [`BURST_WINDOW_MS`] the handler panics, the
//! crash is logged and the supervisor reopens the window ([`crate::supervise`]).

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use iced::widget::shader::{self, Primitive, Viewport};
use iced::{Rectangle, mouse, wgpu};

/// Errors within [`BURST_WINDOW_MS`] that mean the window cannot draw any more.
const BURST: usize = 60;
const BURST_WINDOW_MS: u64 = 10_000;
/// Errors written to the log in full; the rest are counted.
const LOGGED: u32 = 5;

/// Where the handler writes, set once by `main` beside the crash log.
static LOG: OnceLock<PathBuf> = OnceLock::new();

pub fn log_to(file: PathBuf) {
    let _ = LOG.set(file);
}

/// The errors of the last few seconds.
#[derive(Debug, Default)]
pub struct Burst {
    times: VecDeque<u64>,
    seen: u32,
}

impl Burst {
    /// Records an error at `now_ms`; true when they keep coming and the window should end.
    pub fn record(&mut self, now_ms: u64) -> bool {
        self.seen = self.seen.saturating_add(1);
        self.times.push_back(now_ms);
        while self.times.front().is_some_and(|t| now_ms.saturating_sub(*t) > BURST_WINDOW_MS) {
            self.times.pop_front();
        }
        self.times.len() >= BURST
    }
}

fn handle(burst: &Mutex<Burst>, error: wgpu::Error) {
    let (seen, fatal) = {
        let mut burst = burst.lock().unwrap_or_else(|e| e.into_inner());
        let fatal = burst.record(hangar_core::ids::now_ms());
        (burst.seen, fatal)
    };
    if fatal {
        panic!("wgpu kept failing, {BURST} errors in {BURST_WINDOW_MS} ms; the last: {error}");
    }
    if seen > LOGGED {
        return;
    }
    let line = format!("hangar-next: wgpu error {seen}, the frame was dropped: {error}\n");
    eprint!("{line}");
    if let Some(file) = LOG.get() {
        let opened = std::fs::OpenOptions::new().create(true).append(true).open(file);
        if let Ok(mut out) = opened {
            use std::io::Write;
            let _ = out.write_all(line.as_bytes());
        }
    }
}

/// The empty shader widget whose pipeline installs the handler. Release builds only: a
/// debug build keeps wgpu's panic, so a developer sees the error where it happens.
pub fn guard<'a, Message: 'a>() -> iced::Element<'a, Message> {
    iced::widget::shader(Guard).width(0).height(0).into()
}

#[derive(Debug)]
pub struct Guard;

impl<Message> shader::Program<Message> for Guard {
    type State = ();
    type Primitive = Nothing;

    fn draw(&self, _: &(), _: mouse::Cursor, _: Rectangle) -> Nothing {
        Nothing
    }
}

/// Draws nothing; only its pipeline matters.
#[derive(Debug)]
pub struct Nothing;

impl Primitive for Nothing {
    type Pipeline = Installed;

    fn prepare(
        &self,
        _: &mut Installed,
        _: &wgpu::Device,
        _: &wgpu::Queue,
        _: &Rectangle,
        _: &Viewport,
    ) {
    }

    fn draw(&self, _: &Installed, _: &mut wgpu::RenderPass<'_>) -> bool {
        true
    }
}

/// Made once per device, when the guard is first drawn.
pub struct Installed;

impl shader::Pipeline for Installed {
    fn new(device: &wgpu::Device, _: &wgpu::Queue, _: wgpu::TextureFormat) -> Installed {
        if !cfg!(debug_assertions) {
            let burst = Arc::new(Mutex::new(Burst::default()));
            device.on_uncaptured_error(Arc::new(move |error| handle(&burst, error)));
        }
        Installed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_few_errors_are_survived_and_a_steady_stream_ends_the_window() {
        let mut burst = Burst::default();
        for frame in 0..(BURST as u64 - 1) {
            assert!(!burst.record(frame * 16), "frame {frame}");
        }
        assert!(burst.record(1_000), "sixty errors in a second");
        let mut sparse = Burst::default();
        for minute in 0..200 {
            assert!(!sparse.record(minute * 60_000), "one a minute never adds up");
        }
        assert_eq!(sparse.seen, 200);
    }
}
