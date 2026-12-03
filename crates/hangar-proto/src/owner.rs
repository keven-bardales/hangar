//! Who owns a process on Windows, so a client talks only to a daemon its own user started and
//! the daemon's pipe admits only that user.

use std::ffi::c_void;
use std::io;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, LocalFree};
use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows_sys::Win32::Security::{
    EqualSid, GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};

/// A handle closed when dropped.
struct Owned(HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: the handle was returned open by the call that made this value and is closed once.
        unsafe { CloseHandle(self.0) };
    }
}

/// The `TOKEN_USER` of a process's token, in a buffer the SID inside it points into.
struct TokenUserBuf(Vec<u64>);

impl TokenUserBuf {
    fn sid(&self) -> *mut c_void {
        // SAFETY: the buffer was filled by GetTokenInformation(TokenUser) and is 8-byte aligned,
        // which TOKEN_USER needs; its SID points inside the same buffer, alive as long as self.
        unsafe { (*self.0.as_ptr().cast::<TOKEN_USER>()).User.Sid }
    }
}

fn token_user(process: HANDLE) -> io::Result<TokenUserBuf> {
    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: `process` is a valid process handle and `token` a valid out pointer.
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let token = Owned(token);
    let mut needed = 0u32;
    // SAFETY: a null buffer of length 0 only asks for the size, written to `needed`.
    unsafe { GetTokenInformation(token.0, TokenUser, std::ptr::null_mut(), 0, &mut needed) };
    if needed == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut buf = vec![0u64; (needed as usize).div_ceil(8)];
    let len = u32::try_from(buf.len() * 8).map_err(io::Error::other)?;
    // SAFETY: `buf` holds at least `len` writable bytes.
    let ok = unsafe {
        GetTokenInformation(token.0, TokenUser, buf.as_mut_ptr().cast(), len, &mut needed)
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(TokenUserBuf(buf))
}

fn own_token_user() -> io::Result<TokenUserBuf> {
    // SAFETY: the pseudo handle of the current process needs no closing.
    token_user(unsafe { GetCurrentProcess() })
}

/// The SID of the user this process runs as, as text: `S-1-5-21-...`.
pub fn own_sid() -> io::Result<String> {
    let user = own_token_user()?;
    let mut text: *mut u16 = std::ptr::null_mut();
    // SAFETY: the SID is valid while `user` lives; `text` receives a LocalAlloc'd string.
    if unsafe { ConvertSidToStringSidW(user.sid(), &mut text) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `text` is a NUL-terminated UTF-16 string that ConvertSidToStringSidW allocated.
    let len = (0..).take_while(|&i| unsafe { *text.add(i) } != 0).count();
    // SAFETY: the `len` units before the NUL were just counted inside the allocation.
    let sid = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, len) });
    // SAFETY: the string was allocated by ConvertSidToStringSidW and is freed once.
    unsafe { LocalFree(text.cast()) };
    Ok(sid)
}

/// Whether process `pid` runs as the same user as this one. An error when its token cannot be
/// read, which callers treat as a refusal.
pub fn same_user(pid: u32) -> io::Result<bool> {
    // SAFETY: OpenProcess takes plain values and returns null on failure.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return Err(io::Error::last_os_error());
    }
    let process = Owned(process);
    let theirs = token_user(process.0)?;
    let ours = own_token_user()?;
    // SAFETY: both SIDs are valid while their buffers live.
    Ok(unsafe { EqualSid(theirs.sid(), ours.sid()) } != 0)
}
