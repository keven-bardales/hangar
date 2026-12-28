//! Which window of the profile this process is. The first window has no name and keeps its
//! state in `state/hangar-next`, as it always did; an extra one opened with `--window <name>`
//! keeps its own layout, filter and crash marks in `state/hangar-next/windows/<name>`, so two
//! windows never write each other's files. What belongs to the sessions, not to a window (the
//! marks, the drafts, the events seen), stays shared.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

static NAME: OnceLock<String> = OnceLock::new();

/// The names "Nueva ventana" tries, in order; a window still open keeps its name busy.
const NAMES: [&str; 8] = ["2", "3", "4", "5", "6", "7", "8", "9"];

/// Makes this process the extra window `name`. Called once, from `main`, before any state is
/// read.
pub fn set(name: &str) -> Result<(), String> {
    if !valid(name) {
        return Err(format!("--window takes letters, digits or '-', not {name:?}"));
    }
    NAME.set(name.to_string()).map_err(|_| "--window given twice".to_string())
}

/// A name that is safe as a folder and as part of an AppUserModelID.
fn valid(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 32
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// The extra window's name, `None` in the first window.
pub fn name() -> Option<&'static str> {
    NAME.get().map(String::as_str)
}

/// Whether this is the first window: the one that keeps the filter in `config.json`, polls `gh`
/// and shows the desktop notifications.
pub fn is_main() -> bool {
    name().is_none()
}

/// The folder this window keeps its own state in.
pub fn dir(profile: Option<&Path>) -> PathBuf {
    folder(&hangar_core::config::roots(profile).state, name())
}

fn folder(state: &Path, name: Option<&str>) -> PathBuf {
    let shared = state.join("hangar-next");
    match name {
        None => shared,
        Some(name) => shared.join("windows").join(name),
    }
}

/// The first name of [`NAMES`] no open window holds, so "Nueva ventana" reopens a closed
/// window with the layout and filter it had.
pub fn free_name(profile: Option<&Path>) -> Option<&'static str> {
    let state = hangar_core::config::roots(profile).state;
    NAMES.into_iter().find(|name| !held(&folder(&state, Some(name))))
}

/// Whether a window runs from `dir`: its supervisor holds `window.lock` while it lives.
fn held(dir: &Path) -> bool {
    let path = dir.join("window.lock");
    let Ok(file) = std::fs::OpenOptions::new().write(true).open(&path) else {
        return false;
    };
    file.try_lock().is_err()
}

/// The extra windows open now, by name, with the filters each last saved.
pub fn open_extras(profile: Option<&Path>) -> Vec<(String, hangar_core::config::ViewRecord)> {
    extras_in(&hangar_core::config::roots(profile).state, name())
}

fn extras_in(state: &Path, me: Option<&str>) -> Vec<(String, hangar_core::config::ViewRecord)> {
    let Ok(entries) = std::fs::read_dir(state.join("hangar-next").join("windows")) else {
        return Vec::new();
    };
    let mut open: Vec<(String, hangar_core::config::ViewRecord)> = entries
        .flatten()
        .map(|e| e.path())
        .filter_map(|dir| {
            let name = dir.file_name()?.to_str()?.to_string();
            let running = valid(&name) && (Some(name.as_str()) == me || held(&dir));
            running.then(|| {
                let kept = crate::local::WindowRecord::read(&dir.join("window.json"));
                (name, kept.filters.unwrap_or_default())
            })
        })
        .collect();
    open.sort_by(|a, b| a.0.cmp(&b.0));
    open
}

/// Starts another window of this profile, with the first free name.
pub fn open_new(profile: Option<&Path>) -> Result<String, String> {
    let name = free_name(profile).ok_or("ya hay nueve ventanas abiertas")?;
    let exe = std::env::current_exe().map_err(|e| format!("no encuentro el programa: {e}"))?;
    let mut command = hangar_core::platform::command(&exe);
    if let Some(profile) = profile {
        command.arg("--profile").arg(profile);
    }
    command.args(["--window", name]);
    command.spawn().map_err(|e| format!("no se abrió la ventana: {e}"))?;
    Ok(name.to_string())
}

/// Opens every extra window that carries a letter and is not open yet, so the windows he
/// set apart come back with Hangar.
pub fn reopen_lettered(profile: Option<&Path>) {
    let state = hangar_core::config::roots(profile).state;
    let Ok(entries) = std::fs::read_dir(state.join("hangar-next").join("windows")) else {
        return;
    };
    for dir in entries.flatten().map(|e| e.path()) {
        let Some(name) = dir.file_name().and_then(|n| n.to_str()).map(String::from) else {
            continue;
        };
        let kept = crate::local::WindowRecord::read(&dir.join("window.json"));
        if !valid(&name) || kept.badge.is_none() || held(&dir) {
            continue;
        }
        if let Err(e) = spawn(profile, &name) {
            eprintln!("hangar-next: the window {name} did not reopen: {e}");
        }
    }
}

fn spawn(profile: Option<&Path>, name: &str) -> std::io::Result<()> {
    let exe = std::env::current_exe()?;
    let mut command = hangar_core::platform::command(&exe);
    if let Some(profile) = profile {
        command.arg("--profile").arg(profile);
    }
    command.args(["--window", name]).spawn().map(|_| ())
}

/// The command line that opens this window, for a button pinned to the taskbar.
#[cfg(any(windows, test))]
fn relaunch_command(exe: &Path, profile: Option<&Path>, name: &str) -> String {
    let mut line = format!("\"{}\"", exe.display());
    if let Some(profile) = profile {
        line.push_str(&format!(" --profile \"{}\"", profile.display()));
    }
    line.push_str(&format!(" --window {name}"));
    line
}

/// Writes the window's lettered icon next to its state and, for an extra window, tells the
/// taskbar its id, name, icon and command, so pinning its button reopens this same window.
/// Runs on its own thread: it waits for the window to exist.
#[cfg(windows)]
pub fn mark_taskbar(profile: Option<PathBuf>, letter: Option<char>, rgba: Vec<u8>, size: u32) {
    let spawned = std::thread::Builder::new().name("hangar-next taskbar".into()).spawn(move || {
        let Some(name) = name() else { return };
        let ico = dir(profile.as_deref()).join("icon.ico");
        if let Some(bytes) = crate::badge::ico(&rgba, size)
            && let Err(e) = std::fs::write(&ico, bytes)
        {
            eprintln!("hangar-next: the window's icon was not written: {e}");
        }
        let Ok(exe) = std::env::current_exe() else { return };
        let label = match letter {
            Some(letter) => format!("Hangar {letter}"),
            None => format!("Hangar {name}"),
        };
        let command = relaunch_command(&exe, profile.as_deref(), name);
        for _ in 0..50 {
            if let Some(window) = taskbar::own_window() {
                if let Err(e) = taskbar::mark(window, name, &command, &label, &ico) {
                    eprintln!("hangar-next: the taskbar did not take the window's details: {e}");
                }
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
    });
    if let Err(e) = spawned {
        eprintln!("hangar-next: could not start the taskbar thread: {e}");
    }
}

/// This process's window, as the raw handle Win32 calls take.
#[cfg(windows)]
pub fn own_window() -> Option<windows_sys::Win32::Foundation::HWND> {
    taskbar::own_window().map(|w| w.0)
}

#[cfg(not(windows))]
pub fn mark_taskbar(_: Option<PathBuf>, _: Option<char>, _: Vec<u8>, _: u32) {}

#[cfg(windows)]
mod taskbar {
    use std::path::Path;
    use windows::Win32::Foundation::{HWND, PROPERTYKEY};
    use windows::Win32::Storage::EnhancedStorage::{
        PKEY_AppUserModel_ID, PKEY_AppUserModel_RelaunchCommand,
        PKEY_AppUserModel_RelaunchDisplayNameResource, PKEY_AppUserModel_RelaunchIconResource,
    };
    use windows::Win32::System::Com::StructuredStorage::{
        PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0,
    };
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemAlloc};
    use windows::Win32::System::Variant::VT_LPWSTR;
    use windows::Win32::UI::Shell::PropertiesSystem::{
        IPropertyStore, SHGetPropertyStoreForWindow,
    };
    use windows::core::PWSTR;

    /// This process's main window: visible, top level and without an owner.
    pub fn own_window() -> Option<HWND> {
        use windows_sys::Win32::Foundation::{HWND as RawHwnd, LPARAM};
        use windows_sys::Win32::System::Threading::GetCurrentProcessId;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            EnumWindows, GW_OWNER, GetWindow, GetWindowThreadProcessId, IsWindowVisible,
        };
        unsafe extern "system" fn each(window: RawHwnd, found: LPARAM) -> i32 {
            let mut pid = 0u32;
            // SAFETY: `window` comes from EnumWindows and `pid` is a local it writes once.
            unsafe { GetWindowThreadProcessId(window, &mut pid) };
            // SAFETY: plain queries on a window handle EnumWindows gave.
            let ours = pid == unsafe { GetCurrentProcessId() }
                && unsafe { IsWindowVisible(window) } != 0
                && unsafe { GetWindow(window, GW_OWNER) }.is_null();
            if !ours {
                return 1;
            }
            // SAFETY: `found` is the address of the Option below, alive for the whole walk.
            unsafe { *(found as *mut Option<isize>) = Some(window as isize) };
            0
        }
        let mut found: Option<isize> = None;
        // SAFETY: the callback writes only to `found`, which outlives the call.
        unsafe { EnumWindows(Some(each), &mut found as *mut Option<isize> as LPARAM) };
        found.map(|w| HWND(w as *mut core::ffi::c_void))
    }

    /// Sets the window's AppUserModelID and what a pinned button runs, shows and draws.
    pub fn mark(
        window: HWND,
        name: &str,
        command: &str,
        label: &str,
        ico: &Path,
    ) -> windows::core::Result<()> {
        // SAFETY: initializes COM for this thread, which only does this.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        // SAFETY: `window` is a live top-level window of this process.
        let store: IPropertyStore = unsafe { SHGetPropertyStoreForWindow(window) }?;
        let id = format!("dev.keven.Hangar.window.{name}");
        let icon = format!("{},0", ico.display());
        let values: [(&PROPERTYKEY, &str); 4] = [
            (&PKEY_AppUserModel_ID, &id),
            (&PKEY_AppUserModel_RelaunchCommand, command),
            (&PKEY_AppUserModel_RelaunchDisplayNameResource, label),
            (&PKEY_AppUserModel_RelaunchIconResource, &icon),
        ];
        for (key, value) in values {
            let wide: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
            // The shell frees the string it is given with the COM allocator, so it is copied
            // into memory from that allocator; Rust's memory there corrupts the heap.
            let bytes = wide.len() * std::mem::size_of::<u16>();
            // SAFETY: asks COM for `bytes` bytes; a null answer is checked before use.
            let text = unsafe { CoTaskMemAlloc(bytes) } as *mut u16;
            if text.is_null() {
                return Err(windows::core::Error::from_hresult(
                    windows::Win32::Foundation::E_OUTOFMEMORY,
                ));
            }
            // SAFETY: `text` holds `wide.len()` u16s and does not overlap `wide`.
            unsafe { std::ptr::copy_nonoverlapping(wide.as_ptr(), text, wide.len()) };
            let variant = PROPVARIANT {
                Anonymous: PROPVARIANT_0 {
                    Anonymous: std::mem::ManuallyDrop::new(PROPVARIANT_0_0 {
                        vt: VT_LPWSTR,
                        wReserved1: 0,
                        wReserved2: 0,
                        wReserved3: 0,
                        Anonymous: PROPVARIANT_0_0_0 { pwszVal: PWSTR(text) },
                    }),
                },
            };
            // SAFETY: the variant holds a COM-allocated string, which the store takes.
            unsafe { store.SetValue(key, &variant) }?;
        }
        // SAFETY: a plain call on the store above.
        unsafe { store.Commit() }
    }
}

/// The arguments that reopen this same window after a crash.
pub fn args() -> Vec<String> {
    name().map(|n| vec!["--window".to_string(), n.to_string()]).unwrap_or_default()
}

/// Gives an extra window its own taskbar button: Windows stacks windows by AppUserModelID, and
/// every `hangar-next.exe` gets the same one unless the process names its own.
#[cfg(windows)]
pub fn own_taskbar_button() {
    let Some(name) = name() else { return };
    let id: Vec<u16> = format!("dev.keven.Hangar.window.{name}")
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: `id` is a NUL-terminated UTF-16 string that outlives the call, which copies it.
    let result = unsafe {
        windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(id.as_ptr())
    };
    if result < 0 {
        eprintln!("hangar-next: the window's taskbar id was refused: {result:#x}");
    }
}

#[cfg(not(windows))]
pub fn own_taskbar_button() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_extra_window_keeps_its_state_apart_and_the_first_where_it_always_did() {
        let state = Path::new("/s");
        assert_eq!(folder(state, None), Path::new("/s/hangar-next"));
        assert_eq!(folder(state, Some("2")), Path::new("/s/hangar-next/windows/2"));
    }

    #[test]
    fn a_pinned_button_reopens_this_window_with_its_profile() {
        let exe = Path::new("C:/H/hangar-next.exe");
        assert_eq!(
            relaunch_command(exe, Some(Path::new("C:/H/profile")), "2"),
            "\"C:/H/hangar-next.exe\" --profile \"C:/H/profile\" --window 2"
        );
        assert_eq!(relaunch_command(exe, None, "p"), "\"C:/H/hangar-next.exe\" --window p");
    }

    #[test]
    fn a_window_name_is_a_safe_folder_name() {
        assert!(valid("2") && valid("proyecto-a"));
        for bad in ["", "../x", "a b", "a/b", "a\\b", &"x".repeat(33)] {
            assert!(!valid(bad), "{bad:?}");
        }
    }

    #[test]
    fn only_the_open_extra_windows_count_with_their_saved_filters() {
        let dir = std::env::temp_dir().join(format!("hangar-extras-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let filter = |project: &str| hangar_core::config::ViewRecord {
            project: Some(PathBuf::from(project)),
            ..Default::default()
        };
        for (name, project) in [("3", "/w/api"), ("2", "/w/portal"), ("4", "/w/kiosk")] {
            let record =
                crate::local::WindowRecord { filters: Some(filter(project)), ..Default::default() };
            std::fs::create_dir_all(folder(&dir, Some(name))).unwrap();
            std::fs::write(
                folder(&dir, Some(name)).join("window.json"),
                serde_json::to_string(&record).unwrap(),
            )
            .unwrap();
        }
        let lock = std::fs::File::create(folder(&dir, Some("3")).join("window.lock")).unwrap();
        lock.try_lock().unwrap();
        let open = extras_in(&dir, Some("2"));
        let names: Vec<&str> = open.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["2", "3"], "itself and the held one, by name; 4 is closed");
        assert_eq!(open[1].1, filter("/w/api"));
        drop(lock);
        assert_eq!(extras_in(&dir, None).len(), 0, "the first window, with no extra one open");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_first_name_no_window_holds_is_the_new_one() {
        let dir = std::env::temp_dir().join(format!("hangar-instance-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let two = folder(&dir, Some("2"));
        assert!(!held(&two), "no lock file yet");
        std::fs::create_dir_all(&two).unwrap();
        let lock = std::fs::File::create(two.join("window.lock")).unwrap();
        lock.try_lock().unwrap();
        assert!(held(&two), "an open window holds it");
        let free = NAMES.into_iter().find(|n| !held(&folder(&dir, Some(n))));
        assert_eq!(free, Some("3"));
        drop(lock);
        assert!(!held(&two), "closed, its name is free again");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
