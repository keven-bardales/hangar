//! The API keys of the speech services: each read from its environment variable or from a
//! file only this user can read, which the settings screen writes. Never in `config.json`,
//! never logged, never shown whole.

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

/// A service that takes an API key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Service {
    Gemini,
    ElevenLabs,
}

impl Service {
    pub const ALL: [Service; 2] = [Service::Gemini, Service::ElevenLabs];

    /// The variable that wins over the file.
    pub fn env(self) -> &'static str {
        match self {
            Service::Gemini => "GEMINI_API_KEY",
            Service::ElevenLabs => "ELEVENLABS_API_KEY",
        }
    }

    /// The name settings and files use.
    pub fn slug(self) -> &'static str {
        match self {
            Service::Gemini => "gemini",
            Service::ElevenLabs => "elevenlabs",
        }
    }

    /// The key file under a config folder.
    pub fn file_in(self, config_dir: &Path) -> PathBuf {
        config_dir.join("speech").join(format!("{}_key", self.slug()))
    }

    /// The key file of this process's profile.
    pub fn file(self) -> PathBuf {
        self.file_in(&crate::config::config_dir())
    }

    /// The key of this process: its variable, else its file in `config_dir`.
    pub fn read_in(self, config_dir: &Path) -> Option<String> {
        read_with(std::env::var(self.env()).ok(), &self.file_in(config_dir))
    }

    /// Where the key of this process comes from.
    pub fn found_in(self, config_dir: &Path) -> Found {
        found_with(std::env::var(self.env()).ok(), &self.file_in(config_dir))
    }
}

/// Where a key was found, for the settings screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    None,
    /// In the variable; the screen says so and does not show it.
    Env,
    /// In the file; the last four characters, so the user can tell which key it is.
    File(String),
}

/// The key, from `env` (the value of the service's variable) or else the file.
pub fn read_with(env: Option<String>, file: &Path) -> Option<String> {
    env.map(|k| k.trim().to_string())
        .filter(|k| !k.is_empty())
        .or_else(|| std::fs::read_to_string(file).ok().map(|k| k.trim().to_string()))
        .filter(|k| !k.is_empty())
}

/// Where the key of this process comes from.
pub fn found_with(env: Option<String>, file: &Path) -> Found {
    if env.is_some_and(|k| !k.trim().is_empty()) {
        return Found::Env;
    }
    match read_with(None, file) {
        Some(key) => Found::File(hint(&key)),
        None => Found::None,
    }
}

/// `…wxyz`: enough of a key to recognise it, never enough to use it.
pub fn hint(key: &str) -> String {
    let chars: Vec<char> = key.chars().collect();
    match chars.len() {
        0..=7 => "…".to_string(),
        n => format!("…{}", chars[n - 4..].iter().collect::<String>()),
    }
}

/// Writes `key` to `file` with only this user able to read it, or removes the file when the
/// key is empty.
pub fn store(file: &Path, key: &str) -> Result<()> {
    let key = key.trim();
    if key.is_empty() {
        return match std::fs::remove_file(file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(e).context("could not remove the key file")
            }
            _ => Ok(()),
        };
    }
    crate::config::write_atomic(file, key.as_bytes()).context("could not write the key file")?;
    restrict(file).inspect_err(|_| {
        // A key nobody could make private is not left readable on disk.
        let _ = std::fs::remove_file(file);
    })
}

#[cfg(unix)]
fn restrict(file: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o600))
        .context("could not make the key file private")
}

/// Replaces the file's access list with one entry, full control for this process's user, and
/// stops it inheriting any other from its folder.
#[cfg(windows)]
fn restrict(file: &Path) -> Result<()> {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, LocalFree};
    use windows_sys::Win32::Security::Authorization::{
        EXPLICIT_ACCESS_W, SE_FILE_OBJECT, SET_ACCESS, SetEntriesInAclW, SetNamedSecurityInfoW,
        TRUSTEE_IS_SID, TRUSTEE_IS_USER, TRUSTEE_W,
    };
    use windows_sys::Win32::Security::{
        ACL, DACL_SECURITY_INFORMATION, GetTokenInformation, NO_INHERITANCE,
        PROTECTED_DACL_SECURITY_INFORMATION, TOKEN_QUERY, TOKEN_USER, TokenUser,
    };
    use windows_sys::Win32::Storage::FileSystem::FILE_ALL_ACCESS;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: the pseudo handle of this process needs no closing; `token` is a valid out pointer.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return Err(std::io::Error::last_os_error()).context("could not read this user");
    }
    let mut buf = vec![0u64; 64];
    let mut needed = 0u32;
    // SAFETY: `buf` holds 512 writable, 8-byte aligned bytes, more than a TOKEN_USER takes.
    let ok =
        unsafe { GetTokenInformation(token, TokenUser, buf.as_mut_ptr().cast(), 512, &mut needed) };
    // SAFETY: the token was opened above and is closed once.
    unsafe { CloseHandle(token) };
    if ok == 0 {
        return Err(std::io::Error::last_os_error()).context("could not read this user");
    }
    // SAFETY: GetTokenInformation filled `buf` with a TOKEN_USER whose SID points inside it.
    let sid = unsafe { (*buf.as_ptr().cast::<TOKEN_USER>()).User.Sid };
    let access = EXPLICIT_ACCESS_W {
        grfAccessPermissions: FILE_ALL_ACCESS,
        grfAccessMode: SET_ACCESS,
        grfInheritance: NO_INHERITANCE,
        Trustee: TRUSTEE_W {
            pMultipleTrustee: std::ptr::null_mut(),
            MultipleTrusteeOperation: 0,
            TrusteeForm: TRUSTEE_IS_SID,
            TrusteeType: TRUSTEE_IS_USER,
            ptstrName: sid.cast(),
        },
    };
    let mut acl: *mut ACL = std::ptr::null_mut();
    // SAFETY: one valid entry whose SID lives in `buf`; `acl` receives a LocalAlloc'd list.
    let made = unsafe { SetEntriesInAclW(1, &access, std::ptr::null(), &mut acl) };
    if made != 0 {
        return Err(std::io::Error::from_raw_os_error(made as i32))
            .context("could not make the key file's access list");
    }
    let mut path: Vec<u16> = file.as_os_str().to_string_lossy().encode_utf16().chain([0]).collect();
    // SAFETY: `path` is NUL-terminated, `acl` came from SetEntriesInAclW and outlives the call.
    let set = unsafe {
        SetNamedSecurityInfoW(
            path.as_mut_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            acl,
            std::ptr::null(),
        )
    };
    // SAFETY: the list was allocated by SetEntriesInAclW and is freed once.
    unsafe { LocalFree(acl.cast()) };
    if set != 0 {
        return Err(std::io::Error::from_raw_os_error(set as i32))
            .context("could not make the key file private");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAKE: &str = "test-key-not-real-0000wxyz";

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hangar-key-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn the_variable_wins_over_the_file_and_only_a_hint_is_shown() {
        let dir = scratch("read");
        let file = Service::Gemini.file_in(&dir);
        assert_eq!(read_with(None, &file), None);
        assert_eq!(found_with(None, &file), Found::None);
        store(&file, &format!("  {FAKE}\n")).unwrap();
        assert_eq!(read_with(None, &file).as_deref(), Some(FAKE));
        assert_eq!(read_with(Some("env-fake".into()), &file).as_deref(), Some("env-fake"));
        assert_eq!(read_with(Some("  ".into()), &file).as_deref(), Some(FAKE));
        assert_eq!(found_with(None, &file), Found::File("…wxyz".into()));
        assert_eq!(found_with(Some("env-fake".into()), &file), Found::Env);
        assert_eq!(hint("short"), "…");
        assert_ne!(Service::ElevenLabs.file_in(&dir), file, "one file per service");
        store(&file, "").unwrap();
        assert!(!file.exists(), "an empty key removes the file");
        store(&file, "").unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn the_key_file_is_private_to_the_user() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("mode");
        let file = Service::Gemini.file_in(&dir);
        store(&file, FAKE).unwrap();
        let mode = std::fs::metadata(&file).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn the_key_file_grants_only_its_user_and_inherits_nothing() {
        let dir = scratch("acl");
        let file = Service::Gemini.file_in(&dir);
        store(&file, FAKE).unwrap();
        let out = std::process::Command::new("icacls").arg(&file).output().unwrap();
        let listing = String::from_utf8_lossy(&out.stdout);
        let entries: Vec<&str> = listing.lines().filter(|l| l.contains(":(")).collect();
        assert_eq!(entries.len(), 1, "one entry: {listing}");
        assert!(!listing.contains("(I)"), "nothing inherited: {listing}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), FAKE, "the user still reads it");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
