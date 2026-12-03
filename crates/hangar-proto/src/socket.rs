//! Where the daemon's Unix socket goes when the state folder's path is too long for one.
//!
//! A Unix socket address holds at most 104 bytes on macOS and the BSDs and 108 on Linux,
//! counting the closing NUL. A state folder under a long home or temporary folder (macOS
//! puts `TMPDIR` under `/var/folders/...`) can pass that, and then no daemon could listen.
//! Such a socket moves to a folder of this user's own under `/tmp`, which both the daemon and
//! its clients check before using: a folder another user made first could hold a socket that
//! reads everything a client sends.

#[cfg(unix)]
use std::io;
use std::path::{Path, PathBuf};

/// The longest socket path this system's `sockaddr_un` holds, without the closing NUL.
const SOCKET_PATH_MAX: usize =
    if cfg!(any(target_os = "linux", target_os = "android")) { 107 } else { 103 };

/// The folder short sockets go in: fixed rather than `TMPDIR`, which is the long one on macOS.
const SHORT_ROOT: &str = "/tmp";

/// The socket for `state`: inside it when the path fits, else `<root>/hangar-<uid>/<hash>.sock`,
/// named by the same FNV-1a hash of the state folder that names a profile's Windows pipe.
pub(crate) fn socket_path(state: &Path, uid: u32, root: &Path) -> PathBuf {
    let natural = state.join("hangard.sock");
    if natural.as_os_str().len() <= SOCKET_PATH_MAX {
        return natural;
    }
    short_dir(uid, root).join(format!("{:016x}.sock", crate::fnv1a(state)))
}

fn short_dir(uid: u32, root: &Path) -> PathBuf {
    root.join(format!("hangar-{uid}"))
}

/// The socket for `state` for the user running this process.
pub(crate) fn for_state(state: &Path) -> PathBuf {
    socket_path(state, euid(), Path::new(SHORT_ROOT))
}

#[cfg(unix)]
fn euid() -> u32 {
    // SAFETY: geteuid takes no arguments, cannot fail and only reads the process's own ids.
    unsafe { libc::geteuid() }
}

/// Never asked for: there are no Unix sockets where there is no `geteuid`.
#[cfg(not(unix))]
fn euid() -> u32 {
    0
}

/// The short-socket folder `socket` sits in, when it is one: the only folder Hangar puts a
/// socket in that it does not own already through the user's state folder.
#[cfg(unix)]
fn short_parent(socket: &Path, uid: u32, root: &Path) -> Option<PathBuf> {
    let parent = socket.parent()?;
    (parent == short_dir(uid, root)).then(|| parent.to_path_buf())
}

/// Before listening on `socket`: creates its short folder with mode 0700 when it needs one,
/// and refuses a folder that is not this user's alone.
#[cfg(unix)]
pub(crate) fn prepare(socket: &Path) -> io::Result<()> {
    prepare_in(socket, euid(), Path::new(SHORT_ROOT))
}

/// Before connecting to `socket`: refuses a short folder that is not this user's alone, so a
/// client never talks to a socket another user could have put there.
#[cfg(unix)]
pub(crate) fn check(socket: &Path) -> io::Result<()> {
    check_in(socket, euid(), Path::new(SHORT_ROOT))
}

#[cfg(unix)]
fn prepare_in(socket: &Path, uid: u32, root: &Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    let Some(dir) = short_parent(socket, uid, root) else { return Ok(()) };
    match std::fs::DirBuilder::new().mode(0o700).create(&dir) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
        _ => {}
    }
    private(&dir, uid)
}

#[cfg(unix)]
fn check_in(socket: &Path, uid: u32, root: &Path) -> io::Result<()> {
    match short_parent(socket, uid, root) {
        Some(dir) => private(&dir, uid),
        None => Ok(()),
    }
}

/// Whether `dir` itself (not what a link points to) is a folder owned by `uid` that nobody else
/// can open. In a sticky `/tmp`, nobody else can then rename or replace it either.
#[cfg(unix)]
fn private(dir: &Path, uid: u32) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::symlink_metadata(dir)?;
    let refuse = |why: &str| {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("refusing the daemon's socket folder {}: {why}", dir.display()),
        ))
    };
    if meta.file_type().is_symlink() {
        return refuse("it is a symbolic link");
    }
    if !meta.is_dir() {
        return refuse("it is not a folder");
    }
    if meta.uid() != uid {
        return refuse(&format!("it belongs to user {}, not {uid}", meta.uid()));
    }
    if meta.mode() & 0o077 != 0 {
        return refuse(&format!("others can open it (mode {:o})", meta.mode() & 0o777));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_state_path_that_fits_keeps_its_socket_inside() {
        let state = Path::new("/home/alex/.local/state/hangar");
        assert_eq!(socket_path(state, 501, Path::new("/tmp")), state.join("hangard.sock"));
    }

    #[test]
    fn a_state_path_too_long_for_a_socket_moves_it_to_a_short_folder_per_user() {
        let state = PathBuf::from(format!("/var/folders/9d/{}/T/profile/state", "x".repeat(80)));
        let socket = socket_path(&state, 501, Path::new("/tmp"));
        assert_eq!(socket.parent(), Some(Path::new("/tmp/hangar-501")));
        assert!(socket.as_os_str().len() <= SOCKET_PATH_MAX);
        assert_eq!(socket, socket_path(&state, 501, Path::new("/tmp")), "daemon and client agree");
        let other = state.parent().unwrap().join("other");
        assert_ne!(socket, socket_path(&other, 501, Path::new("/tmp")), "one socket per state");
        assert_ne!(socket.parent(), socket_path(&state, 502, Path::new("/tmp")).parent());
    }

    #[cfg(unix)]
    mod unix {
        use super::super::*;
        use std::os::unix::fs::{MetadataExt, PermissionsExt};

        fn scratch(name: &str) -> PathBuf {
            let dir = std::env::temp_dir()
                .join(format!("hangar-proto-socket-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            dir
        }

        fn long_state() -> PathBuf {
            PathBuf::from(format!("/nowhere/{}/state", "s".repeat(120)))
        }

        #[test]
        fn the_daemon_makes_the_short_folder_private_and_a_client_accepts_it() {
            let root = scratch("made");
            let uid = euid();
            let socket = socket_path(&long_state(), uid, &root);
            assert_eq!(check_in(&socket, uid, &root).unwrap_err().kind(), io::ErrorKind::NotFound);
            prepare_in(&socket, uid, &root).unwrap();
            let meta = std::fs::symlink_metadata(socket.parent().unwrap()).unwrap();
            assert_eq!(meta.mode() & 0o777, 0o700);
            check_in(&socket, uid, &root).unwrap();
            prepare_in(&socket, uid, &root).unwrap();
            std::fs::remove_dir_all(root).unwrap();
        }

        #[test]
        fn a_short_folder_of_another_user_is_refused_by_daemon_and_client() {
            let root = scratch("other");
            let uid = euid();
            let socket = socket_path(&long_state(), uid, &root);
            prepare_in(&socket, uid, &root).unwrap();
            // The folder is ours, so to the code a different expected uid is another user's.
            let socket_of = socket_path(&long_state(), uid + 1, &root);
            std::fs::rename(socket.parent().unwrap(), socket_of.parent().unwrap()).unwrap();
            for result in
                [prepare_in(&socket_of, uid + 1, &root), check_in(&socket_of, uid + 1, &root)]
            {
                assert_eq!(result.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
            }
            std::fs::remove_dir_all(root).unwrap();
        }

        #[test]
        fn a_short_folder_that_is_a_link_or_open_to_others_is_refused() {
            let root = scratch("link");
            let uid = euid();
            let socket = socket_path(&long_state(), uid, &root);
            let target = root.join("elsewhere");
            std::fs::create_dir(&target).unwrap();
            std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o700)).unwrap();
            std::os::unix::fs::symlink(&target, socket.parent().unwrap()).unwrap();
            for result in [prepare_in(&socket, uid, &root), check_in(&socket, uid, &root)] {
                assert_eq!(result.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
            }

            std::fs::remove_file(socket.parent().unwrap()).unwrap();
            prepare_in(&socket, uid, &root).unwrap();
            let open = std::fs::Permissions::from_mode(0o777);
            std::fs::set_permissions(socket.parent().unwrap(), open).unwrap();
            for result in [prepare_in(&socket, uid, &root), check_in(&socket, uid, &root)] {
                assert_eq!(result.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
            }
            std::fs::remove_dir_all(root).unwrap();
        }

        #[test]
        fn a_socket_inside_the_state_folder_needs_no_check() {
            let state = Path::new("/home/alex/.local/state/hangar");
            let socket = socket_path(state, euid(), Path::new("/tmp"));
            check_in(&socket, euid(), Path::new("/tmp")).unwrap();
        }
    }
}
