//! What the machine says about its processes, memory and processor, for [`super::Tracker`].
//! Linux reads `/proc`; Windows and macOS ask the system. macOS gives no processor use yet.

use crate::platform::process::{Process, Processes};
use std::collections::{HashMap, HashSet};

/// The pids of `root` and everything under it, `root` first. A parent pid Windows reused for
/// another process could make a loop, so each pid is taken once.
pub fn tree(processes: &[Process], root: u32) -> Vec<u32> {
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    for p in processes {
        if p.pid != p.parent {
            children.entry(p.parent).or_default().push(p.pid);
        }
    }
    let mut found = vec![root];
    let mut seen: HashSet<u32> = HashSet::from([root]);
    let mut at = 0;
    while at < found.len() {
        for child in children.get(&found[at]).into_iter().flatten() {
            if seen.insert(*child) {
                found.push(*child);
            }
        }
        at += 1;
    }
    found
}

/// One look at the processes, to answer which pids live and what a tree takes.
pub struct Probe {
    processes: Vec<Process>,
    alive: HashSet<u32>,
}

impl Probe {
    /// The processes as they are now: one Toolhelp snapshot on Windows, `/proc` on Linux.
    pub fn take() -> Probe {
        Probe::of(crate::platform::process::system().all())
    }

    pub fn of(processes: Vec<Process>) -> Probe {
        let alive = processes.iter().map(|p| p.pid).collect();
        Probe { processes, alive }
    }

    pub fn alive(&self, pid: u32) -> bool {
        pid > 0 && self.alive.contains(&pid)
    }

    /// The memory `root` and its descendants take now, in MB, with `memory` reading one pid's
    /// in bytes. `None` when not one of them could be read.
    pub fn tree_mb_with(&self, root: u32, memory: &dyn Fn(u32) -> Option<u64>) -> Option<u64> {
        if !self.alive(root) {
            return None;
        }
        let bytes: Vec<u64> = tree(&self.processes, root).into_iter().filter_map(memory).collect();
        (!bytes.is_empty()).then(|| bytes.iter().sum::<u64>() / (1024 * 1024))
    }

    /// [`Probe::tree_mb_with`] with this machine's own reading.
    pub fn tree_mb(&self, root: u32) -> Option<u64> {
        self.tree_mb_with(root, &process_bytes)
    }
}

/// The resident memory of one process in bytes: its working set on Windows, its RSS elsewhere.
pub fn process_bytes(pid: u32) -> Option<u64> {
    imp::process_bytes(pid)
}

/// The machine's total and available memory in MB.
pub fn memory() -> Option<(u64, u64)> {
    imp::memory()
}

/// Processor use between one sample and the next.
#[derive(Debug, Default)]
pub struct Cpu {
    /// Idle and total time at the last sample, in the system's own unit.
    last: Option<(u64, u64)>,
}

impl Cpu {
    /// The percentage of processor time spent busy since the previous call; `None` the first
    /// time or where it cannot be read.
    pub fn sample(&mut self) -> Option<u8> {
        let now = imp::cpu_times()?;
        let before = self.last.replace(now)?;
        busy_percent(before, now)
    }
}

/// Busy share between two `(idle, total)` readings, 0 to 100.
pub fn busy_percent(before: (u64, u64), after: (u64, u64)) -> Option<u8> {
    let total = after.1.checked_sub(before.1)?;
    let idle = after.0.checked_sub(before.0)?;
    if total == 0 {
        return None;
    }
    let busy = total.saturating_sub(idle);
    Some(((busy * 100 + total / 2) / total).min(100) as u8)
}

/// The machine's state now, with `cpu` keeping the previous processor sample.
pub fn machine(cpu: &mut Cpu) -> Option<super::Machine> {
    let (total_mb, available_mb) = memory()?;
    Some(super::Machine { total_mb, available_mb, cpu_percent: cpu.sample() })
}

/// `MemTotal` and `MemAvailable` of `/proc/meminfo`, in MB.
pub fn parse_meminfo(text: &str) -> Option<(u64, u64)> {
    let field = |name: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix(name))
            .and_then(|rest| rest.trim_start_matches(':').split_whitespace().next())
            .and_then(|kb| kb.parse::<u64>().ok())
    };
    Some((field("MemTotal")? / 1024, field("MemAvailable")? / 1024))
}

/// Idle and total jiffies of the first line of `/proc/stat`. Idle counts I/O wait too.
pub fn parse_proc_stat(text: &str) -> Option<(u64, u64)> {
    let line = text.lines().find(|l| l.starts_with("cpu "))?;
    let values: Vec<u64> = line.split_whitespace().skip(1).filter_map(|v| v.parse().ok()).collect();
    if values.len() < 4 {
        return None;
    }
    let idle = values[3] + values.get(4).copied().unwrap_or(0);
    Some((idle, values.iter().sum()))
}

/// Resident pages, the second field of `/proc/<pid>/statm`.
pub fn parse_statm(text: &str) -> Option<u64> {
    text.split_whitespace().nth(1)?.parse().ok()
}

#[cfg(target_os = "linux")]
mod imp {
    pub fn process_bytes(pid: u32) -> Option<u64> {
        let text = std::fs::read_to_string(format!("/proc/{pid}/statm")).ok()?;
        // SAFETY: sysconf only reads a system constant.
        let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        let page = u64::try_from(page).ok().filter(|p| *p > 0).unwrap_or(4096);
        Some(super::parse_statm(&text)? * page)
    }

    pub fn memory() -> Option<(u64, u64)> {
        super::parse_meminfo(&std::fs::read_to_string("/proc/meminfo").ok()?)
    }

    pub fn cpu_times() -> Option<(u64, u64)> {
        super::parse_proc_stat(&std::fs::read_to_string("/proc/stat").ok()?)
    }
}

#[cfg(windows)]
mod imp {
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME};
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    use windows_sys::Win32::System::Threading::{
        GetSystemTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    pub fn process_bytes(pid: u32) -> Option<u64> {
        // SAFETY: plain call; the handle is checked and closed below.
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle.is_null() {
            return None;
        }
        // SAFETY: PROCESS_MEMORY_COUNTERS is plain data, so zeroed is valid.
        let mut counters: PROCESS_MEMORY_COUNTERS = unsafe { std::mem::zeroed() };
        let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        counters.cb = size;
        // SAFETY: the handle is open and the buffer is one live struct of the size passed.
        let ok = unsafe { K32GetProcessMemoryInfo(handle, &mut counters, size) } != 0;
        // SAFETY: the handle is open and owned here alone.
        unsafe { CloseHandle(handle) };
        ok.then_some(counters.WorkingSetSize as u64)
    }

    pub fn memory() -> Option<(u64, u64)> {
        // SAFETY: MEMORYSTATUSEX is plain data, so zeroed is valid; its length is set below.
        let mut status: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
        status.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        // SAFETY: the buffer is one live struct with its length set.
        if unsafe { GlobalMemoryStatusEx(&mut status) } == 0 {
            return None;
        }
        const MB: u64 = 1024 * 1024;
        Some((status.ullTotalPhys / MB, status.ullAvailPhys / MB))
    }

    pub fn cpu_times() -> Option<(u64, u64)> {
        let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let (mut idle, mut kernel, mut user) = (zero, zero, zero);
        // SAFETY: three live FILETIMEs for the call to fill.
        if unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } == 0 {
            return None;
        }
        let value = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
        // Kernel time already includes idle time.
        Some((value(idle), value(kernel) + value(user)))
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use std::ffi::{c_int, c_void};

    pub fn process_bytes(pid: u32) -> Option<u64> {
        // SAFETY: proc_taskinfo is plain data, so zeroed is valid.
        let mut info: libc::proc_taskinfo = unsafe { std::mem::zeroed() };
        let size = c_int::try_from(std::mem::size_of::<libc::proc_taskinfo>()).ok()?;
        let into = (&raw mut info).cast::<c_void>();
        let pid = c_int::try_from(pid).ok()?;
        // SAFETY: the buffer is one live proc_taskinfo and `size` is its size.
        let read = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTASKINFO, 0, into, size) };
        (read == size).then_some(info.pti_resident_size)
    }

    /// Total memory, and the share of it `kern.memorystatus_level` says is free to use, in MB.
    pub fn memory() -> Option<(u64, u64)> {
        let total: u64 = by_name(c"hw.memsize")?;
        let level: c_int = by_name(c"kern.memorystatus_level")?;
        let level = u64::try_from(level).ok()?.min(100);
        const MB: u64 = 1024 * 1024;
        Some((total / MB, total / MB * level / 100))
    }

    /// Processor ticks need the Mach host port, which the `libc` crate no longer offers.
    pub fn cpu_times() -> Option<(u64, u64)> {
        None
    }

    /// A number `sysctlbyname` gives, read into a `T` of exactly the size it answers with.
    fn by_name<T: Default>(name: &std::ffi::CStr) -> Option<T> {
        let mut value = T::default();
        let mut size = std::mem::size_of::<T>();
        let into = (&raw mut value).cast::<c_void>();
        // SAFETY: `name` ends with a zero and `value` is one live T whose size `size` gives.
        let asked =
            unsafe { libc::sysctlbyname(name.as_ptr(), into, &mut size, std::ptr::null_mut(), 0) };
        (asked == 0 && size == std::mem::size_of::<T>()).then_some(value)
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod imp {
    pub fn process_bytes(_pid: u32) -> Option<u64> {
        None
    }

    pub fn memory() -> Option<(u64, u64)> {
        None
    }

    pub fn cpu_times() -> Option<(u64, u64)> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(pid: u32, parent: u32) -> Process {
        Process { pid, parent, name: format!("p{pid}") }
    }

    #[test]
    fn a_tree_holds_the_root_and_every_descendant_and_nothing_else() {
        let processes = vec![p(1, 0), p(10, 1), p(11, 10), p(12, 10), p(13, 12), p(20, 1)];
        let mut found = tree(&processes, 10);
        found.sort();
        assert_eq!(found, vec![10, 11, 12, 13]);
    }

    #[test]
    fn a_loop_of_reused_parent_pids_ends() {
        let processes = vec![p(5, 6), p(6, 5), p(7, 7)];
        let mut found = tree(&processes, 5);
        found.sort();
        assert_eq!(found, vec![5, 6]);
    }

    #[test]
    fn a_tree_s_memory_is_the_sum_of_its_processes_and_a_dead_root_has_none() {
        let probe = Probe::of(vec![p(10, 1), p(11, 10), p(12, 11), p(30, 1)]);
        let bytes = |pid: u32| match pid {
            10 => Some(100 * 1024 * 1024),
            11 => Some(300 * 1024 * 1024),
            12 => None,
            _ => Some(9_999 * 1024 * 1024),
        };
        assert_eq!(probe.tree_mb_with(10, &bytes), Some(400));
        assert_eq!(probe.tree_mb_with(99, &bytes), None);
        assert!(probe.alive(30));
        assert!(!probe.alive(0));
    }

    #[test]
    fn linux_files_are_read_into_megabytes_and_jiffies() {
        let meminfo = "MemTotal:       16303428 kB\nMemFree:  1 kB\nMemAvailable:    8151714 kB\n";
        assert_eq!(parse_meminfo(meminfo), Some((15921, 7960)));
        assert_eq!(parse_meminfo("MemTotal: 10 kB\n"), None);
        let stat = "cpu  100 0 100 700 100 0 0 0 0 0\ncpu0 1 1 1 1\n";
        assert_eq!(parse_proc_stat(stat), Some((800, 1000)));
        assert_eq!(parse_statm("5000 1200 300 1 0 900 0"), Some(1200));
    }

    #[test]
    fn processor_use_is_the_busy_share_between_samples() {
        assert_eq!(busy_percent((800, 1000), (850, 1200)), Some(75));
        assert_eq!(busy_percent((800, 1000), (800, 1000)), None);
        assert_eq!(busy_percent((900, 1000), (800, 1200)), None);
    }
}
