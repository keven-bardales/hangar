//! Frame times, key to frame latency, CPU and memory while the panes are busy.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gtk4::prelude::*;
use gtk4::{self as gtk, glib};

const WARMUP: Duration = Duration::from_secs(3);
const KEY_EVERY: Duration = Duration::from_millis(173);

#[derive(Default)]
pub struct Bench {
    work: RefCell<Vec<f64>>,
    gaps: RefCell<Vec<f64>>,
    latency: RefCell<Vec<f64>>,
    started: Cell<Option<Instant>>,
    last: Cell<Option<Instant>>,
    sent: Cell<Option<(u32, Instant)>>,
    /// A key whose answer arrived and waits for the frame that shows it.
    arrived: Cell<Option<Instant>>,
    recording: Cell<bool>,
    lost: Cell<u32>,
}

impl Bench {
    /// Call with every title the first pane reports.
    pub fn title(&self, title: &str) {
        if let Some((n, at)) = self.sent.get()
            && title == format!("echo {n}")
        {
            self.sent.set(None);
            self.arrived.set(Some(at));
        }
    }

    pub fn run(
        self: Rc<Self>,
        window: &gtk::Window,
        seconds: u64,
        label: String,
        send: impl Fn(&str) + 'static,
        extra: impl Fn() -> String + 'static,
    ) {
        let clock = window.frame_clock().expect("a mapped window has a frame clock");
        let this = self.clone();
        clock.connect_before_paint(move |_| this.started.set(Some(Instant::now())));
        let this = self.clone();
        clock.connect_after_paint(move |_| {
            let now = Instant::now();
            if let Some(at) = this.arrived.take()
                && this.recording.get()
            {
                this.latency.borrow_mut().push(ms(now - at));
            }
            if this.recording.get() {
                if let Some(start) = this.started.get() {
                    this.work.borrow_mut().push(ms(now - start));
                }
                if let Some(last) = this.last.get() {
                    this.gaps.borrow_mut().push(ms(now - last));
                }
            }
            this.last.set(Some(now));
        });
        let window = window.clone();
        glib::timeout_add_local_once(WARMUP, move || {
            self.recording.set(true);
            let (begin, cpu) = (Instant::now(), cpu_seconds());
            let count = Cell::new(0u32);
            let this = self.clone();
            glib::timeout_add_local(KEY_EVERY, move || {
                if this.sent.get().is_some() {
                    this.lost.set(this.lost.get() + 1);
                }
                count.set(count.get() + 1);
                this.sent.set(Some((count.get(), Instant::now())));
                send(&format!("{}\r", count.get()));
                glib::ControlFlow::Continue
            });
            glib::timeout_add_local_once(Duration::from_secs(seconds), move || {
                let wall = begin.elapsed().as_secs_f64();
                let used = cpu_seconds() - cpu;
                println!("== {label}, {seconds} s");
                println!("frame work ms      {}", summary(&self.work));
                println!("frame interval ms  {}", summary(&self.gaps));
                println!("key to frame ms    {}", summary(&self.latency));
                println!("keys unanswered    {}", self.lost.get());
                println!("cpu                {:.1}% of one core", 100.0 * used / wall);
                println!("rss                {:.0} MiB", rss_mib());
                println!("{}", extra());
                window.close();
                std::process::exit(0);
            });
        });
    }
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn summary(values: &RefCell<Vec<f64>>) -> String {
    let mut v = values.borrow().clone();
    if v.is_empty() {
        return "no samples".to_string();
    }
    v.sort_by(f64::total_cmp);
    let at = |p: f64| v[((v.len() - 1) as f64 * p) as usize];
    format!("p50 {:.2}  p95 {:.2}  max {:.2}  n {}", at(0.5), at(0.95), v[v.len() - 1], v.len())
}

/// This process only: the panes' children are the same load whatever draws them.
#[cfg(unix)]
fn cpu_seconds() -> f64 {
    let mut usage = std::mem::MaybeUninit::<libc::rusage>::zeroed();
    // SAFETY: getrusage fills the struct it is given, and zeroed is a valid rusage.
    let usage = unsafe {
        libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr());
        usage.assume_init()
    };
    let seconds = |t: libc::timeval| t.tv_sec as f64 + t.tv_usec as f64 / 1e6;
    seconds(usage.ru_utime) + seconds(usage.ru_stime)
}

#[cfg(unix)]
fn rss_mib() -> f64 {
    std::fs::read_to_string("/proc/self/statm")
        .ok()
        .and_then(|s| s.split(' ').nth(1)?.parse::<f64>().ok())
        .map_or(0.0, |pages| pages * 4096.0 / 1048576.0)
}

#[cfg(windows)]
fn cpu_seconds() -> f64 {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let (mut created, mut ended, mut kernel, mut user) = (zero, zero, zero, zero);
    // SAFETY: every pointer is to a live FILETIME and the handle is this process.
    unsafe {
        GetProcessTimes(GetCurrentProcess(), &mut created, &mut ended, &mut kernel, &mut user);
    }
    let seconds =
        |t: FILETIME| ((t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64) as f64 / 1e7;
    seconds(kernel) + seconds(user)
}

#[cfg(windows)]
fn rss_mib() -> f64 {
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    // SAFETY: PROCESS_MEMORY_COUNTERS is plain integers, so zeroed is valid.
    let mut info: PROCESS_MEMORY_COUNTERS = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    // SAFETY: the pointer is to a live struct of the size passed, for this process.
    unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut info, size) };
    info.WorkingSetSize as f64 / 1048576.0
}
