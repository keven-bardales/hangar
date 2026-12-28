//! The processes of this machine: which ones are agents, what they were started with, and how a
//! session's whole tree is ended.

#[cfg(any(not(windows), test))]
use std::path::Path;

/// One running process.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Process {
    pub pid: u32,
    pub parent: u32,
    /// The program, without `.exe`.
    pub name: String,
}

/// What a program is called, without the folder it came from or Windows' suffix.
#[cfg(any(windows, test))]
pub fn program_name(name: &str) -> &str {
    let name = name.rsplit(['/', '\\']).next().unwrap_or(name);
    match name.len().checked_sub(4) {
        Some(at) if name.is_char_boundary(at) && name[at..].eq_ignore_ascii_case(".exe") => {
            &name[..at]
        }
        _ => name,
    }
}

/// The name and parent pid in a `/proc/<pid>/stat` line. The name sits in parentheses and may
/// itself hold spaces or parentheses, so it ends at the last `)`.
#[cfg(any(not(windows), test))]
pub fn parse_stat(text: &str) -> Option<(String, u32)> {
    let open = text.find('(')?;
    let close = text.rfind(')')?;
    let name = text.get(open + 1..close)?.to_string();
    let mut fields = text.get(close + 1..)?.split_whitespace();
    let _state = fields.next()?;
    let parent = fields.next()?.parse().ok()?;
    Some((name, parent))
}

/// Where processes are read from, so a test can give its own.
pub trait Processes {
    fn all(&self) -> Vec<Process>;
    fn one(&self, pid: u32) -> Option<Process>;
    /// The environment it started with, as `NAME=value` entries ended by a zero.
    fn environ(&self, pid: u32) -> Option<Vec<u8>>;
    /// The arguments it was started with, the program first. `None` when they cannot be read.
    fn cmdline(&self, _pid: u32) -> Option<Vec<String>> {
        None
    }
}

/// Linux's `/proc/<pid>/cmdline`: every argument ended by a zero.
pub fn split_nul(bytes: &[u8]) -> Vec<String> {
    bytes
        .split(|b| *b == 0)
        .filter(|a| !a.is_empty())
        .map(|a| String::from_utf8_lossy(a).into_owned())
        .collect()
}

/// A Windows command line split the way `CommandLineToArgvW` splits arguments: spaces part
/// them, double quotes group, backslashes before a quote are halved and an odd one escapes it.
pub fn split_windows(line: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut started = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                let mut slashes = 1;
                while chars.peek() == Some(&'\\') {
                    chars.next();
                    slashes += 1;
                }
                if chars.peek() == Some(&'"') {
                    current.extend(std::iter::repeat_n('\\', slashes / 2));
                    if slashes % 2 == 1 {
                        chars.next();
                        current.push('"');
                    }
                } else {
                    current.extend(std::iter::repeat_n('\\', slashes));
                }
                started = true;
            }
            '"' => {
                quoted = !quoted;
                started = true;
            }
            ' ' | '\t' if !quoted => {
                if started {
                    args.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            c => {
                current.push(c);
                started = true;
            }
        }
    }
    if started {
        args.push(current);
    }
    args
}

/// Linux's `/proc`, or a folder shaped like it.
#[cfg(any(not(windows), test))]
pub struct ProcDir<'a>(pub &'a Path);

#[cfg(any(not(windows), test))]
impl Processes for ProcDir<'_> {
    fn all(&self) -> Vec<Process> {
        let Ok(entries) = std::fs::read_dir(self.0) else { return Vec::new() };
        entries
            .flatten()
            .filter_map(|e| e.file_name().to_str()?.parse().ok())
            .filter_map(|pid| self.one(pid))
            .collect()
    }

    fn one(&self, pid: u32) -> Option<Process> {
        let stat = std::fs::read_to_string(self.0.join(pid.to_string()).join("stat")).ok()?;
        let (name, parent) = parse_stat(&stat)?;
        Some(Process { pid, parent, name })
    }

    fn environ(&self, pid: u32) -> Option<Vec<u8>> {
        // Another user's process refuses the read, which is fine: it is not the user's session.
        std::fs::read(self.0.join(pid.to_string()).join("environ")).ok()
    }

    fn cmdline(&self, pid: u32) -> Option<Vec<String>> {
        let bytes = std::fs::read(self.0.join(pid.to_string()).join("cmdline")).ok()?;
        Some(split_nul(&bytes))
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn system() -> ProcDir<'static> {
    ProcDir(Path::new("/proc"))
}

#[cfg(target_os = "macos")]
pub fn system() -> macos::Libproc {
    macos::Libproc
}

/// The arguments and environment in a macOS `KERN_PROCARGS2` buffer: the argument count as a
/// native `int`, the executable's path, zeros up to the first argument, then every argument
/// and every `NAME=value` entry each ended by a zero, the environment ending at an empty one.
#[cfg(any(target_os = "macos", test))]
pub fn split_procargs(buffer: &[u8]) -> Option<(Vec<String>, Vec<u8>)> {
    let count = usize::try_from(i32::from_ne_bytes(buffer.get(..4)?.try_into().ok()?)).ok()?;
    let rest = &buffer[4..];
    let path_end = rest.iter().position(|b| *b == 0)?;
    let first = path_end + rest[path_end..].iter().position(|b| *b != 0)?;
    let mut strings = rest[first..].split(|b| *b == 0);
    let args: Vec<String> =
        strings.by_ref().take(count).map(|a| String::from_utf8_lossy(a).into_owned()).collect();
    if args.len() < count {
        return None;
    }
    let mut environ = Vec::new();
    for entry in strings.take_while(|e| !e.is_empty()) {
        environ.extend_from_slice(entry);
        environ.push(0);
    }
    Some((args, environ))
}

#[cfg(windows)]
pub fn system() -> windows::Toolhelp {
    windows::Toolhelp::new()
}

/// UTF-16 environment blocks, as Windows keeps them, in the shape Linux gives.
#[cfg(any(windows, test))]
pub fn environ_from_wide(block: &[u16]) -> Vec<u8> {
    let mut out = Vec::new();
    for entry in block.split(|unit| *unit == 0) {
        if entry.is_empty() {
            break;
        }
        out.extend_from_slice(String::from_utf16_lossy(entry).as_bytes());
        out.push(0);
    }
    out
}

/// Ends a session: its shell and everything the shell started.
#[cfg(unix)]
pub fn hang_up(pid: i32) {
    // SAFETY: kill(2) only sends a signal; the terminal starts the shell as a process group
    // leader, so -pid targets the group. A stale pid at worst signals nothing.
    unsafe {
        libc::kill(-pid, libc::SIGHUP);
        libc::kill(pid, libc::SIGHUP);
    }
}

#[cfg(windows)]
pub fn hang_up(pid: i32) {
    // Off this thread: taskkill walks the process tree before it answers.
    std::thread::spawn(move || {
        let ended =
            super::command("taskkill.exe").args(["/T", "/F", "/PID"]).arg(pid.to_string()).output();
        if let Err(error) = ended {
            eprintln!("hangar: no pude cerrar el proceso {pid}: {error}");
        }
    });
}

/// Takes a process off Windows' power throttling, which keeps programs without a window on the
/// slow cores. One that chose its own throttling, as browsers do for hidden tabs, keeps it.
/// Returns whether it runs unthrottled because of this call.
#[cfg(windows)]
pub fn run_unthrottled(pid: u32) -> bool {
    windows::run_unthrottled(pid)
}

/// macOS has no `/proc`: libproc lists processes and `sysctl` gives what each started with.
#[cfg(target_os = "macos")]
mod macos {
    use super::{Process, Processes, split_procargs};
    use std::ffi::{c_int, c_void};

    pub struct Libproc;

    impl Processes for Libproc {
        fn all(&self) -> Vec<Process> {
            // SAFETY: a null buffer of size 0 only asks how many processes there are.
            let count = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
            let Ok(count) = usize::try_from(count) else { return Vec::new() };
            // Room for processes started between the two calls.
            let mut pids: Vec<c_int> = vec![0; count + 64];
            let bytes = c_int::try_from(std::mem::size_of_val(pids.as_slice())).unwrap_or(0);
            // SAFETY: the buffer is live and `bytes` is its size.
            let found = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), bytes) };
            let Ok(found) = usize::try_from(found) else { return Vec::new() };
            pids.truncate(found.min(pids.len()));
            pids.into_iter()
                .filter_map(|pid| u32::try_from(pid).ok())
                .filter_map(|pid| self.one(pid))
                .collect()
        }

        fn one(&self, pid: u32) -> Option<Process> {
            // SAFETY: proc_bsdinfo is plain data, so zeroed is valid.
            let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
            let size = c_int::try_from(std::mem::size_of::<libc::proc_bsdinfo>()).ok()?;
            let target = c_int::try_from(pid).ok()?;
            let flavor = libc::PROC_PIDTBSDINFO;
            let into = (&raw mut info).cast::<c_void>();
            // SAFETY: the buffer is one live proc_bsdinfo and `size` is its size.
            let read = unsafe { libc::proc_pidinfo(target, flavor, 0, into, size) };
            if read != size {
                return None;
            }
            let text = |field: &[libc::c_char]| {
                let bytes: Vec<u8> = field.iter().map(|c| c.to_ne_bytes()[0]).collect();
                let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
                String::from_utf8_lossy(&bytes[..end]).into_owned()
            };
            let long = text(&info.pbi_name);
            let name = if long.is_empty() { text(&info.pbi_comm) } else { long };
            Some(Process { pid, parent: info.pbi_ppid, name })
        }

        fn environ(&self, pid: u32) -> Option<Vec<u8>> {
            // Another user's process refuses the read, which is fine: it is not the user's session.
            Some(split_procargs(&procargs(pid)?)?.1)
        }

        fn cmdline(&self, pid: u32) -> Option<Vec<String>> {
            Some(split_procargs(&procargs(pid)?)?.0)
        }
    }

    /// The `KERN_PROCARGS2` buffer of `pid`, at most `KERN_ARGMAX` bytes.
    fn procargs(pid: u32) -> Option<Vec<u8>> {
        let mut max: c_int = 0;
        let mut size = std::mem::size_of::<c_int>();
        let mut name = [libc::CTL_KERN, libc::KERN_ARGMAX];
        let into = (&raw mut max).cast::<c_void>();
        // SAFETY: `name` holds two ints and `max` is one live int whose size `size` gives.
        let asked =
            unsafe { libc::sysctl(name.as_mut_ptr(), 2, into, &mut size, std::ptr::null_mut(), 0) };
        if asked != 0 {
            return None;
        }
        let mut buffer = vec![0u8; usize::try_from(max).ok()?];
        let mut size = buffer.len();
        let mut name = [libc::CTL_KERN, libc::KERN_PROCARGS2, c_int::try_from(pid).ok()?];
        let into = buffer.as_mut_ptr().cast::<c_void>();
        // SAFETY: `name` holds three ints and the buffer is live with its length in `size`.
        let read =
            unsafe { libc::sysctl(name.as_mut_ptr(), 3, into, &mut size, std::ptr::null_mut(), 0) };
        if read != 0 {
            return None;
        }
        buffer.truncate(size);
        Some(buffer)
    }
}

#[cfg(windows)]
mod windows {
    use super::{Process, Processes, environ_from_wide, program_name, split_windows};
    use std::ffi::c_void;
    use windows_sys::Wdk::System::Threading::{NtQueryInformationProcess, ProcessBasicInformation};
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        GetProcessInformation, OpenProcess, PROCESS_BASIC_INFORMATION,
        PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        PROCESS_POWER_THROTTLING_STATE, PROCESS_QUERY_INFORMATION,
        PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_INFORMATION, PROCESS_VM_READ,
        ProcessPowerThrottling, SetProcessInformation,
    };

    /// Offsets of 64-bit Windows, the only kind Hangar is built for: the process block points at
    /// the parameters, and they hold the environment and its size in bytes.
    const PEB_PARAMETERS: usize = 0x20;
    const PARAMETERS_ENVIRONMENT: usize = 0x80;
    const PARAMETERS_ENVIRONMENT_SIZE: usize = 0x3F0;
    /// The parameters' `CommandLine`: its length in bytes, then a pointer to its text.
    const PARAMETERS_COMMAND_LINE: usize = 0x70;
    const MAX_COMMAND_LINE: usize = 64 * 1024;
    const MAX_ENVIRONMENT: usize = 1 << 20;

    /// The processes as they were when it was made.
    pub struct Toolhelp(Vec<Process>);

    struct Handle(HANDLE);

    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: the handle is open and owned by this value alone.
            unsafe { CloseHandle(self.0) };
        }
    }

    impl Toolhelp {
        pub fn new() -> Toolhelp {
            Toolhelp(snapshot())
        }
    }

    impl Processes for Toolhelp {
        fn all(&self) -> Vec<Process> {
            self.0.clone()
        }

        fn one(&self, pid: u32) -> Option<Process> {
            self.0.iter().find(|p| p.pid == pid).cloned()
        }

        fn environ(&self, pid: u32) -> Option<Vec<u8>> {
            environ(pid)
        }

        fn cmdline(&self, pid: u32) -> Option<Vec<String>> {
            let wide = command_line(pid)?;
            Some(split_windows(&String::from_utf16_lossy(&wide)))
        }
    }

    fn snapshot() -> Vec<Process> {
        let mut found = Vec::new();
        // SAFETY: plain call; the handle is checked and closed by `Handle`.
        let handle = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if handle == INVALID_HANDLE_VALUE {
            return found;
        }
        let handle = Handle(handle);
        // SAFETY: PROCESSENTRY32W is plain data, so zeroed is valid, and its size is set below.
        let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        // SAFETY: the handle is a live snapshot and the entry is one live struct of that size.
        let mut more = unsafe { Process32FirstW(handle.0, &mut entry) } != 0;
        while more {
            let end = entry.szExeFile.iter().position(|u| *u == 0).unwrap_or(0);
            let name = String::from_utf16_lossy(&entry.szExeFile[..end]);
            found.push(Process {
                pid: entry.th32ProcessID,
                parent: entry.th32ParentProcessID,
                name: program_name(&name).to_lowercase(),
            });
            // SAFETY: as above.
            more = unsafe { Process32NextW(handle.0, &mut entry) } != 0;
        }
        found
    }

    /// The mechanisms a process controls itself, and which of those are throttled.
    fn throttling(process: &Handle) -> Option<(u32, u32)> {
        let mut state = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: 0,
            StateMask: 0,
        };
        let size = std::mem::size_of_val(&state) as u32;
        // SAFETY: the buffer is one live struct of the size passed.
        let ok = unsafe {
            GetProcessInformation(process.0, ProcessPowerThrottling, (&raw mut state).cast(), size)
        };
        (ok != 0).then_some((state.ControlMask, state.StateMask))
    }

    pub fn run_unthrottled(pid: u32) -> bool {
        let access = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_INFORMATION;
        // SAFETY: plain call; the handle is checked and closed by `Handle`.
        let handle = unsafe { OpenProcess(access, 0, pid) };
        if handle.is_null() {
            return false;
        }
        let process = Handle(handle);
        if throttling(&process).is_none_or(|(controlled, _)| controlled != 0) {
            return false;
        }
        // Controlled and not throttled: Windows stops deciding by whether it has a window.
        let state = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
            StateMask: 0,
        };
        let size = std::mem::size_of_val(&state) as u32;
        // SAFETY: the struct is live and of the size passed.
        unsafe {
            SetProcessInformation(
                process.0,
                ProcessPowerThrottling,
                (&raw const state).cast(),
                size,
            ) != 0
        }
    }

    #[cfg(test)]
    pub fn throttling_of(pid: u32) -> Option<(u32, u32)> {
        // SAFETY: plain call; the handle is checked and closed by `Handle`.
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        (!handle.is_null()).then(|| Handle(handle)).as_ref().and_then(throttling)
    }

    fn read(process: &Handle, at: usize, into: &mut [u8]) -> Option<()> {
        let mut got = 0usize;
        // SAFETY: the buffer is live and of the length given; a bad remote address makes the
        // call fail, which is what the return value says.
        let ok = unsafe {
            ReadProcessMemory(
                process.0,
                at as *const c_void,
                into.as_mut_ptr().cast(),
                into.len(),
                &mut got,
            )
        };
        (ok != 0 && got == into.len()).then_some(())
    }

    fn read_usize(process: &Handle, at: usize) -> Option<usize> {
        let mut bytes = [0u8; 8];
        read(process, at, &mut bytes)?;
        usize::try_from(u64::from_le_bytes(bytes)).ok()
    }

    /// An open handle on the process and the address of its parameters block.
    fn parameters(pid: u32) -> Option<(Handle, usize)> {
        // SAFETY: plain call; the handle is checked and closed by `Handle`.
        let handle = unsafe { OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, 0, pid) };
        if handle.is_null() {
            return None;
        }
        let process = Handle(handle);
        // SAFETY: PROCESS_BASIC_INFORMATION is plain data, so zeroed is valid.
        let mut info: PROCESS_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: the buffer is one live struct of the size passed.
        let status = unsafe {
            NtQueryInformationProcess(
                process.0,
                ProcessBasicInformation,
                (&raw mut info).cast(),
                std::mem::size_of::<PROCESS_BASIC_INFORMATION>() as u32,
                std::ptr::null_mut(),
            )
        };
        if status != 0 {
            return None;
        }
        let parameters = read_usize(&process, info.PebBaseAddress as usize + PEB_PARAMETERS)?;
        Some((process, parameters))
    }

    fn command_line(pid: u32) -> Option<Vec<u16>> {
        let (process, parameters) = parameters(pid)?;
        let mut length = [0u8; 2];
        read(&process, parameters + PARAMETERS_COMMAND_LINE, &mut length)?;
        let size = usize::from(u16::from_le_bytes(length));
        if size == 0 || size > MAX_COMMAND_LINE {
            return None;
        }
        let at = read_usize(&process, parameters + PARAMETERS_COMMAND_LINE + 8)?;
        let mut bytes = vec![0u8; size];
        read(&process, at, &mut bytes)?;
        Some(bytes.as_chunks::<2>().0.iter().map(|pair| u16::from_le_bytes(*pair)).collect())
    }

    fn environ(pid: u32) -> Option<Vec<u8>> {
        let (process, parameters) = parameters(pid)?;
        let at = read_usize(&process, parameters + PARAMETERS_ENVIRONMENT)?;
        let size = read_usize(&process, parameters + PARAMETERS_ENVIRONMENT_SIZE)?;
        if size == 0 || size > MAX_ENVIRONMENT {
            return None;
        }
        let mut bytes = vec![0u8; size];
        read(&process, at, &mut bytes)?;
        let wide: Vec<u16> =
            bytes.as_chunks::<2>().0.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
        Some(environ_from_wide(&wide))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_are_named_without_folder_or_suffix() {
        assert_eq!(program_name("claude.exe"), "claude");
        assert_eq!(program_name(r"C:\x y\Claude.EXE"), "Claude");
        assert_eq!(program_name("/usr/bin/claude"), "claude");
        assert_eq!(program_name("ñ.exe"), "ñ");
        assert_eq!(program_name("añño"), "añño");
    }

    #[test]
    fn a_windows_command_line_splits_like_command_line_to_argv() {
        let line = r#"chrome.exe "--user-data-dir=C:\Users\Alex Morgan\pw" --remote-debugging-pipe  a\\"b c" "q\"x" end\"#;
        assert_eq!(
            split_windows(line),
            vec![
                "chrome.exe",
                r"--user-data-dir=C:\Users\Alex Morgan\pw",
                "--remote-debugging-pipe",
                r"a\b c",
                "q\"x",
                r"end\",
            ]
        );
        assert!(split_windows("   ").is_empty());
        assert_eq!(split_windows(r#""""#), vec![String::new()]);
    }

    #[test]
    fn this_process_reads_its_own_command_line() {
        let args = system().cmdline(std::process::id()).expect("own command line");
        assert!(args[0].contains("hangar_core"), "{args:?}");
    }

    #[cfg(windows)]
    #[test]
    fn a_running_program_is_taken_off_throttling_once() {
        let mut child = super::super::command("ping.exe")
            .args(["-n", "30", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .expect("ping starts");
        let pid = child.id();
        let before = windows::throttling_of(pid);
        let first = run_unthrottled(pid);
        let after = windows::throttling_of(pid);
        let second = run_unthrottled(pid);
        child.kill().expect("ping stops");
        child.wait().expect("ping ends");
        assert_eq!(before, Some((0, 0)));
        assert!(first);
        assert_eq!(after, Some((1, 0)));
        assert!(!second, "a choice already made is kept");
    }

    #[test]
    fn a_macos_argument_buffer_gives_arguments_and_environment() {
        let mut buffer = 2i32.to_ne_bytes().to_vec();
        buffer.extend_from_slice(b"/usr/bin/claude\0\0\0\0claude\0--resume\0A=1\0B=x y\0\0\0junk");
        let (args, environ) = split_procargs(&buffer).unwrap();
        assert_eq!(args, vec!["claude", "--resume"]);
        assert_eq!(environ, b"A=1\0B=x y\0");
        assert_eq!(split_procargs(&3i32.to_ne_bytes()), None, "no path");
        let mut short = 3i32.to_ne_bytes().to_vec();
        short.extend_from_slice(b"/bin/x\0x\0");
        assert_eq!(split_procargs(&short), None, "fewer arguments than counted");
    }

    #[test]
    fn a_linux_command_line_is_split_on_its_zeros() {
        assert_eq!(split_nul(b"chrome\0--type=renderer\0\0"), vec!["chrome", "--type=renderer"]);
    }

    #[test]
    fn a_wide_environment_reads_like_the_one_of_linux() {
        let block: Vec<u16> = "A=1\0CLAUDE_CONFIG_DIR=C:\\Users\\Alex Morgan\\.claude-work\0\0x"
            .encode_utf16()
            .collect();
        assert_eq!(
            environ_from_wide(&block),
            b"A=1\0CLAUDE_CONFIG_DIR=C:\\Users\\Alex Morgan\\.claude-work\0"
        );
    }
}
