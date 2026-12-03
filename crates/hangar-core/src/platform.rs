//! What differs between the systems Hangar runs on.
//!
//! The decisions are pure functions that take the system as an argument, so the Windows ones are
//! tested on Linux. Only what calls the system itself is behind `cfg`.

use std::path::{Path, PathBuf};
use std::process::Command;

pub mod helpers;
pub mod process;
pub mod recorder;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Unix,
    Windows,
}

impl Os {
    pub const CURRENT: Os = if cfg!(windows) { Os::Windows } else { Os::Unix };
}

/// A program Hangar runs behind the window. On Windows it gets no console of its own, which
/// would otherwise flash on screen at every `git`.
pub fn command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    }
    command
}

/// The real path, without the `\\?\` prefix Windows adds, which git and bash do not accept.
pub fn canonicalize(path: impl AsRef<Path>) -> std::io::Result<PathBuf> {
    let real = std::fs::canonicalize(path)?;
    Ok(match real.to_str() {
        Some(text) if Os::CURRENT == Os::Windows => PathBuf::from(without_verbatim(text)),
        _ => real,
    })
}

/// Whether `a` and `b` name the same file or folder: equal as written, or equal once links
/// are resolved, as `/tmp/x` and `/private/tmp/x` are on macOS. Paths that do not exist are
/// the same only when written the same.
pub fn same_place(a: &Path, b: &Path) -> bool {
    a == b || matches!((canonicalize(a), canonicalize(b)), (Ok(a), Ok(b)) if a == b)
}

pub fn without_verbatim(path: &str) -> String {
    if let Some(share) = path.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{share}");
    }
    path.strip_prefix(r"\\?\").unwrap_or(path).to_string()
}

/// The folder under `projects/` where Claude Code keeps the conversations of `cwd`.
///
/// Claude Code replaces every UTF-16 unit that is not an ASCII letter or digit with a dash, on
/// every system, so a character outside the BMP becomes two dashes.
pub fn project_slug(cwd: &str) -> String {
    let mut slug = String::with_capacity(cwd.len());
    for c in cwd.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c);
        } else {
            slug.extend(std::iter::repeat_n('-', c.len_utf16()));
        }
    }
    slug
}

/// `path` as the system spells it. On Windows that turns Git Bash's `/c/Users` into `C:\Users`.
pub fn native_path(path: &str, os: Os) -> String {
    if os == Os::Unix {
        return path.to_string();
    }
    let path = without_verbatim(path);
    let mut chars = path.chars();
    let drive = match (chars.next(), chars.next(), chars.next()) {
        (Some('/'), Some(d), None | Some('/' | '\\')) if d.is_ascii_alphabetic() => Some(d),
        _ => None,
    };
    let path = match drive {
        Some(d) => format!("{}:\\{}", d.to_ascii_uppercase(), path.get(3..).unwrap_or("")),
        None => path,
    };
    path.replace('/', "\\")
}

/// `value` with `~` expanded and no trailing separator, so two spellings compare equal.
pub fn normalize(value: &str, home: &str, os: Os) -> String {
    let sep = match os {
        Os::Unix => '/',
        Os::Windows => '\\',
    };
    let is_sep = |c: char| c == sep || (os == Os::Windows && c == '/');
    let value = native_path(value, os);
    let trimmed = value.trim_end_matches(is_sep);
    if trimmed == "~" {
        return home.to_string();
    }
    if let Some(rest) = trimmed.strip_prefix('~').filter(|r| r.starts_with(is_sep)) {
        let home = home.trim_end_matches(is_sep);
        return format!("{home}{sep}{}", rest.trim_start_matches(is_sep));
    }
    match trimmed {
        "" => sep.to_string(),
        // `C:` alone is the current folder of that drive, not its root.
        t if os == Os::Windows && t.len() == 2 && t.ends_with(':') => format!("{t}\\"),
        t => t.to_string(),
    }
}

/// What two spellings of one folder share. Windows ignores case, so the key does too.
pub fn path_key(path: &str, os: Os) -> String {
    match os {
        // Component by component, so a doubled slash is not another folder.
        Os::Unix => {
            Path::new(path).components().collect::<PathBuf>().to_string_lossy().into_owned()
        }
        Os::Windows => native_path(path, os).trim_end_matches('\\').to_lowercase(),
    }
}

/// Whether `path` is `base` or lies under it.
pub fn is_under(path: &str, base: &str, os: Os) -> bool {
    match os {
        Os::Unix => Path::new(path).starts_with(base),
        Os::Windows => {
            let (path, base) = (path_key(path, os), path_key(base, os));
            path.strip_prefix(&base).is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'))
        }
    }
}

/// The shell a session runs in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shell {
    Bash(String),
    PowerShell(String),
}

/// Finds it. `var` reads the environment and `exists` the disk, so this runs without either.
///
/// On Windows it is Git Bash: the hooks and the account wrapper are bash. `bin\bash.exe` is the
/// one that sets up Git's own `PATH`. The `bash.exe` in System32 and WindowsApps is WSL's, which
/// sees another file system.
pub fn find_shell(
    os: Os,
    var: impl Fn(&str) -> Option<String>,
    exists: impl Fn(&str) -> bool,
) -> Shell {
    if os == Os::Unix {
        return Shell::Bash("/bin/bash".into());
    }
    let mut tried: Vec<String> = Vec::new();
    tried.extend(var("CLAUDE_CODE_GIT_BASH_PATH").map(|p| native_path(p.trim(), os)));
    for (root, rest) in [
        ("ProgramFiles", r"\Git\bin\bash.exe"),
        ("ProgramW6432", r"\Git\bin\bash.exe"),
        ("ProgramFiles(x86)", r"\Git\bin\bash.exe"),
        ("LOCALAPPDATA", r"\Programs\Git\bin\bash.exe"),
    ] {
        tried.extend(var(root).map(|base| format!("{base}{rest}")));
    }
    let path = var("PATH").unwrap_or_default();
    for dir in path.split(';').map(|d| d.trim_end_matches(['\\', '/'])) {
        let lower = dir.to_lowercase();
        let cut = dir.len().saturating_sub(4);
        if dir.is_empty() || lower.ends_with("system32") || lower.contains("windowsapps") {
            continue;
        }
        // `Git\cmd` holds git.exe and no bash, and is what the installer puts on PATH.
        if dir.get(cut..).is_some_and(|end| end.eq_ignore_ascii_case(r"\cmd")) {
            tried.push(format!(r"{}\bin\bash.exe", &dir[..cut]));
        }
        tried.push(format!(r"{dir}\bash.exe"));
    }
    if let Some(found) = tried.into_iter().find(|p| !p.is_empty() && exists(p)) {
        return Shell::Bash(found);
    }
    let root = var("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    Shell::PowerShell(format!(r"{root}\System32\WindowsPowerShell\v1.0\powershell.exe"))
}

pub fn shell() -> Shell {
    find_shell(Os::CURRENT, |name| std::env::var(name).ok(), |path| Path::new(path).is_file())
}

#[cfg(any(windows, test))]
/// A program path for a Windows command line, where only the arguments are quoted for us.
pub fn quoted_program(path: &str) -> String {
    match path.contains(' ') && !path.starts_with('"') {
        true => format!("\"{path}\""),
        false => path.to_string(),
    }
}

/// A path as it is typed into a session: one word the shell takes literally. A file name may
/// hold a space, `$(...)` or `;`, and typing it bare would split it or run it.
///
/// On Windows the session's shell is Git Bash or PowerShell, and which one is not known here.
/// Both expand `$` and backticks inside double quotes and take single quotes literally, so a
/// path is double-quoted, or single-quoted when it holds `$`, a backtick or `!` (Windows names
/// cannot hold `"`). A name with a single quote as well has no quoting both read the same way,
/// and is not typed: none. Nor is a name with a typographic quote (U+2018 to U+201E), which
/// PowerShell reads as a quote and bash as a letter, or with a control character (C0, DEL or
/// C1), which a terminal would act on before any shell saw the quotes.
pub fn typed_path(path: &str, os: Os) -> Option<String> {
    if path.chars().any(char::is_control) {
        return None;
    }
    if os == Os::Windows && path.chars().any(|c| ('\u{2018}'..='\u{201e}').contains(&c)) {
        return None;
    }
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._-+,:@%~=".contains(c);
    match os {
        Os::Unix if path.chars().all(plain) => Some(path.to_string()),
        Os::Unix => Some(single_quoted(path)),
        Os::Windows => {
            let path = path.replace('\\', "/");
            match (path.contains(['$', '`', '!']), path.contains('\'')) {
                (false, _) => Some(format!("\"{path}\"")),
                (true, false) => Some(format!("'{path}'")),
                (true, true) => None,
            }
        }
    }
}

/// `text` as one single-quoted POSIX shell word.
fn single_quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// `text` as one single-quoted PowerShell string.
pub fn powershell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

/// `a || b || c` for Windows PowerShell, which has no `||`.
pub fn powershell_command(command: &str) -> String {
    let parts: Vec<&str> = command.split("||").map(str::trim).collect();
    let mut out = String::new();
    for (at, part) in parts.iter().enumerate() {
        if at > 0 {
            out.push_str("; if ($LASTEXITCODE -ne 0) { ");
        }
        out.push_str(part);
    }
    out.push_str(&" }".repeat(parts.len() - 1));
    out
}

/// One "open in" entry: the label on screen, the program, and the arguments that come before
/// the folder.
pub type Outside = (&'static str, &'static str, &'static [&'static str]);

/// A terminal with no flag for its starting folder gets one through a shell: the folder is the
/// `$1` the caller appends.
const CD_THEN_SHELL: &str = r#"cd "$1" && exec "${SHELL:-/bin/sh}""#;

/// The editors tried on Linux, in order; `$VISUAL` comes after them.
pub const LINUX_EDITORS: &[Outside] = &[
    // No `-n`: that forces a new window every time. Plain `code <folder>` focuses the window
    // already open on that folder, so a session keeps one editor window.
    ("VS Code", "code", &[]),
    ("VSCodium", "codium", &[]),
    ("Zed", "zed", &[]),
];

/// The file managers tried on Linux; `xdg-open` opens a folder in whichever the desktop uses.
pub const LINUX_FILE_MANAGERS: &[Outside] =
    &[("Gestor de archivos", "nautilus", &[]), ("Gestor de archivos", "xdg-open", &[])];

/// The terminals tried on Linux, each with the flag that names the folder it starts in.
pub const LINUX_TERMINALS: &[Outside] = &[
    ("Terminal", "ptyxis", &["--new-window", "-d"]),
    ("Terminal", "gnome-terminal", &["--working-directory"]),
    ("Terminal", "konsole", &["--workdir"]),
    ("Terminal", "kgx", &["--working-directory"]),
    ("Terminal", "x-terminal-emulator", &["-e", "sh", "-c", CD_THEN_SHELL, "hangar"]),
    ("Terminal", "xterm", &["-e", "sh", "-c", CD_THEN_SHELL, "hangar"]),
];

/// The first of `candidates` that `found` says is installed.
pub fn first_found(candidates: &[Outside], found: impl Fn(&str) -> bool) -> Option<Outside> {
    candidates.iter().copied().find(|(_, program, _)| found(program))
}

/// The editor, the file manager and the terminal behind "open in", by what is installed.
///
/// `found` says whether a program is on `PATH` and `visual` is `$VISUAL`. When nothing of a
/// list is installed its first entry stays, so the error names what a GNOME desktop has.
pub fn choose_outside(
    os: Os,
    found: impl Fn(&str) -> bool,
    visual: Option<&'static str>,
) -> [Outside; 3] {
    match os {
        Os::Windows => [
            ("VS Code", "code.cmd", &[]),
            ("Gestor de archivos", "explorer.exe", &[]),
            ("Terminal", "wt.exe", &["-d"]),
        ],
        Os::Unix => {
            let visual = visual.map(str::trim).filter(|v| !v.is_empty());
            let editor = first_found(LINUX_EDITORS, &found)
                .or_else(|| visual.map(|v| ("Editor", v, &[][..])))
                .unwrap_or(LINUX_EDITORS[0]);
            let files = first_found(LINUX_FILE_MANAGERS, &found).unwrap_or(LINUX_FILE_MANAGERS[0]);
            let terminal = first_found(LINUX_TERMINALS, &found).unwrap_or(LINUX_TERMINALS[0]);
            [editor, files, terminal]
        }
    }
}

/// Whether `program` is an executable file in one of the folders of `PATH`.
pub fn in_path(program: &str) -> bool {
    let Some(path) = std::env::var_os("PATH") else { return false };
    std::env::split_paths(&path).any(|dir| is_executable(&dir.join(program)))
}

fn is_executable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

/// The programs behind "open in": the editor, the file manager and a terminal. On Linux they
/// are looked up on `PATH` once, the first time they are asked for.
pub fn outside_programs(os: Os) -> [Outside; 3] {
    match os {
        Os::Windows => choose_outside(os, |_| true, None),
        Os::Unix => {
            static CHOSEN: std::sync::OnceLock<[Outside; 3]> = std::sync::OnceLock::new();
            *CHOSEN.get_or_init(|| {
                // Leaked once: the choice lives as long as the process.
                let visual: Option<&'static str> =
                    std::env::var("VISUAL").ok().map(|v| &*Box::leak(v.into_boxed_str()));
                choose_outside(Os::Unix, in_path, visual)
            })
        }
    }
}

/// Whether Ctrl and Alt held together are really AltGr typing this character.
///
/// Windows reports AltGr as Ctrl+Alt. A letter or digit of ASCII is never what AltGr types, so a
/// chord on one stays a chord; `@`, `\`, `~` or `€` is text.
pub fn is_altgr_text(typed: Option<char>, ctrl: bool, alt: bool, os: Os) -> bool {
    os == Os::Windows
        && ctrl
        && alt
        && typed.is_some_and(|c| !c.is_control() && c != ' ' && !c.is_ascii_alphanumeric())
}

/// What Shift+Enter writes to the agent.
///
/// Claude Code breaks the line on LF. ConPTY reads an LF as Ctrl+J and, for a program that asked
/// for terminal input, writes it back as LF, so the same byte should arrive. If a Windows build
/// shows otherwise, `HANGAR_SHIFT_ENTER=csi-u` or `=win32` tries the two other forms.
pub fn shift_enter(os: Os, choice: Option<&str>) -> &'static [u8] {
    match (os, choice) {
        (Os::Windows, Some("csi-u")) => b"\x1b[13;2u",
        (Os::Windows, Some("win32")) => b"\x1b[13;28;13;1;16;1_\x1b[13;28;13;0;16;1_",
        _ => b"\n",
    }
}

/// Fills `bytes` with randomness from the system, or says it could not.
pub fn random(bytes: &mut [u8]) -> bool {
    #[cfg(unix)]
    {
        use std::io::Read;
        std::fs::File::open("/dev/urandom").is_ok_and(|mut file| file.read_exact(bytes).is_ok())
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::Security::Cryptography::{
            BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
        };
        // SAFETY: the pointer and length are one live buffer, and no algorithm handle is needed
        // with the system preferred generator.
        let status = unsafe {
            BCryptGenRandom(
                std::ptr::null_mut(),
                bytes.as_mut_ptr(),
                bytes.len() as u32,
                BCRYPT_USE_SYSTEM_PREFERRED_RNG,
            )
        };
        status == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: Os = Os::Windows;
    const HOME: &str = r"C:\Users\Alex Morgan";

    #[cfg(unix)]
    #[test]
    fn a_folder_reached_through_a_link_is_the_same_place() {
        let root = std::env::temp_dir().join(format!("hangar-same-place-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("real/tree")).unwrap();
        std::os::unix::fs::symlink(root.join("real"), root.join("link")).unwrap();
        assert!(same_place(&root.join("link/tree"), &root.join("real/tree")));
        assert!(!same_place(&root.join("link"), &root.join("real/tree")));
        assert!(same_place(Path::new("/no/such/x"), Path::new("/no/such/x")));
        assert!(!same_place(Path::new("/no/such/x"), Path::new("/no/such/y")));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn project_folders_follow_claude_code() {
        assert_eq!(project_slug("/home/k/code"), "-home-k-code");
        assert_eq!(project_slug("/home/k/code/x.y_z"), "-home-k-code-x-y-z");
        assert_eq!(project_slug("/home/k/my repo"), "-home-k-my-repo");
        assert_eq!(project_slug(r"C:\Users\Alex Morgan\code\x.y"), "C--Users-Alex-Morgan-code-x-y");
        assert_eq!(project_slug("/home/k/caf\u{e9}/\u{1f600}"), "-home-k-caf----");
    }

    #[test]
    fn windows_paths_from_bash_and_from_windows_are_one_path() {
        assert_eq!(
            native_path("/c/Users/Alex Morgan/.claude-work", W),
            format!(r"{HOME}\.claude-work")
        );
        assert_eq!(native_path("C:/Users/x", W), r"C:\Users\x");
        assert_eq!(native_path("/d", W), r"D:\");
        assert_eq!(native_path("/c/x", Os::Unix), "/c/x");
        assert_eq!(normalize("~/.claude/", HOME, W), format!(r"{HOME}\.claude"));
        assert_eq!(normalize(r"~\.claude-work", HOME, W), format!(r"{HOME}\.claude-work"));
        assert_eq!(normalize("~", HOME, W), HOME);
        assert_eq!(normalize("C:/", HOME, W), r"C:\");
        assert_eq!(normalize("~/.claude/", "/h", Os::Unix), "/h/.claude");
        assert_eq!(normalize("/", "/h", Os::Unix), "/");
        assert_eq!(
            path_key("/c/Users/ALEX Morgan/.claude-work/", W),
            path_key(r"c:\users\alex morgan\.claude-work", W)
        );
        assert_ne!(path_key("/A", Os::Unix), path_key("/a", Os::Unix));
    }

    #[test]
    fn a_folder_is_under_another_by_whole_names() {
        assert!(is_under(r"C:\Users\k\Code\Client\app", "c:/users/k/code/client", W));
        assert!(is_under(r"C:\x", r"C:\x\", W));
        assert!(!is_under(r"C:\x\clientele", r"C:\x\client", W));
        assert!(!is_under("/h/Code", "/h/code", Os::Unix));
        assert!(is_under("/h/code/a", "/h/code", Os::Unix));
    }

    #[test]
    fn verbatim_prefixes_are_dropped() {
        assert_eq!(without_verbatim(r"\\?\C:\x y"), r"C:\x y");
        assert_eq!(without_verbatim(r"\\?\UNC\srv\share"), r"\\srv\share");
        assert_eq!(without_verbatim(r"C:\x"), r"C:\x");
    }

    fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| pairs.iter().find(|(k, _)| *k == name).map(|(_, v)| v.to_string())
    }

    #[test]
    fn git_bash_is_found_in_order() {
        let vars = [
            ("CLAUDE_CODE_GIT_BASH_PATH", "/d/Git/bin/bash.exe"),
            ("ProgramFiles", r"C:\Program Files"),
            (
                "PATH",
                r"C:\Windows\System32;C:\Users\k\AppData\Local\Microsoft\WindowsApps;E:\Git\cmd",
            ),
        ];
        let find = |there: &[&str]| find_shell(W, env(&vars), |p| there.contains(&p));
        let bash = |p: &str| Shell::Bash(p.to_string());
        let all =
            [r"D:\Git\bin\bash.exe", r"C:\Program Files\Git\bin\bash.exe", r"E:\Git\bin\bash.exe"];
        assert_eq!(find(&all), bash(all[0]));
        assert_eq!(find(&all[1..]), bash(all[1]));
        assert_eq!(find(&all[2..]), bash(all[2]));
    }

    #[test]
    fn folders_with_accents_on_path_do_not_panic() {
        let vars = [("PATH", r"C:\Compañía;C:\Iñaki;C:\ñandú;İ\cmd;C:\Año\Git\CMD")];
        let found = find_shell(W, env(&vars), |p| p == r"C:\Año\Git\bin\bash.exe");
        assert_eq!(found, Shell::Bash(r"C:\Año\Git\bin\bash.exe".into()));
    }

    #[test]
    fn a_typed_path_is_one_word_that_the_shell_never_runs() {
        let typed = |path: &str, os: Os| typed_path(path, os).expect(path);
        assert_eq!(typed("/h/clips/1.png", Os::Unix), "/h/clips/1.png", "plain stays plain");
        // A space used to split the path in two; it is quoted now, like every other character
        // a POSIX shell would read.
        assert_eq!(typed("/h/a b.png", Os::Unix), "'/h/a b.png'");
        assert_eq!(typed("/h/$(rm -rf ~).png", Os::Unix), "'/h/$(rm -rf ~).png'");
        assert_eq!(typed("/h/it's;x.png", Os::Unix), r"'/h/it'\''s;x.png'");
        assert_eq!(typed(r"C:\Users\Alex Morgan\p.png", W), "\"C:/Users/Alex Morgan/p.png\"");
        // Git Bash and PowerShell both expand `$` and backticks inside double quotes and take
        // single quotes literally, so those paths are single-quoted.
        assert_eq!(typed(r"C:\s\$(calc).png", W), "'C:/s/$(calc).png'");
        assert_eq!(typed(r"C:\s\a`b.png", W), "'C:/s/a`b.png'");
        // A quote alone is safe inside double quotes in both shells.
        assert_eq!(typed(r"C:\s\it's.png", W), "\"C:/s/it's.png\"");
    }

    /// No quoting reads the same in Git Bash and PowerShell when a name holds both a single
    /// quote and `$`: bash's `'\''` ends the string in PowerShell, so the rest would run there.
    #[test]
    fn a_path_with_a_control_character_is_not_typed() {
        // A newline would run what precedes it; an escape would drive the terminal.
        for os in [Os::Unix, W] {
            assert_eq!(typed_path("/h/a\nrm -rf ~\n.png", os), None);
            assert_eq!(typed_path("/h/a\x1b[201~.png", os), None);
            assert_eq!(typed_path("/h/a\x7f.png", os), None);
            assert_eq!(typed_path("/h/a\u{9b}201~.png", os), None, "a C1 control too");
        }
    }

    /// PowerShell reads `“ ” „` as double quotes and `‘ ’ ‚ ‛` as single ones, which bash
    /// keeps literal, so no quoting holds such a name in both.
    #[test]
    fn a_windows_path_with_a_typographic_quote_is_not_typed() {
        assert_eq!(typed_path("C:\\s\\a\u{201d}; Write-Host PWNED-DQ; \u{201c}b.png", W), None);
        assert_eq!(typed_path("C:\\s\\a\u{2019}; Write-Host PWNED-SQ; \u{2018}$.png", W), None);
        for quote in '\u{2018}'..='\u{201e}' {
            assert_eq!(typed_path(&format!("C:\\s\\a{quote}b.png"), W), None, "{quote}");
        }
        assert_eq!(
            typed_path("/h/a\u{201c}b.png", Os::Unix).as_deref(),
            Some("'/h/a\u{201c}b.png'"),
            "POSIX shells keep them literal inside single quotes"
        );
    }

    #[test]
    fn a_windows_path_no_shell_reads_the_same_way_is_not_typed() {
        assert_eq!(typed_path(r"C:\s\x'$(Write-Host PWNED-PS)'.png", W), None);
        assert_eq!(typed_path(r"C:\s\it's `x`.png", W), None);
        assert_eq!(typed_path(r"C:\s\it's !x.png", W), None);
    }

    #[test]
    fn a_doubled_slash_is_the_same_folder() {
        assert_eq!(path_key("/h//.claude-work", Os::Unix), path_key("/h/.claude-work", Os::Unix));
    }

    #[test]
    fn open_in_picks_the_first_installed_program_of_each_kind() {
        let only = |names: &'static [&'static str]| move |p: &str| names.contains(&p);
        let gnome = choose_outside(Os::Unix, only(&["code", "nautilus", "ptyxis"]), None);
        assert_eq!(gnome[0].1, "code");
        assert_eq!(gnome[1].1, "nautilus");
        assert_eq!(gnome[2], ("Terminal", "ptyxis", &["--new-window", "-d"][..]));
        let kde = choose_outside(Os::Unix, only(&["codium", "xdg-open", "konsole"]), None);
        assert_eq!(kde[0], ("VSCodium", "codium", &[][..]));
        assert_eq!(kde[1].1, "xdg-open");
        assert_eq!(kde[2], ("Terminal", "konsole", &["--workdir"][..]));
        let older = choose_outside(Os::Unix, only(&["zed", "gnome-terminal", "kgx"]), None);
        assert_eq!(older[0].1, "zed");
        assert_eq!(older[2].1, "gnome-terminal");
        assert_eq!(older[2].2, ["--working-directory"]);
    }

    #[test]
    fn open_in_falls_back_to_visual_then_to_the_gnome_names() {
        let bare = choose_outside(Os::Unix, |p| p == "xterm", Some("gvim"));
        assert_eq!(bare[0], ("Editor", "gvim", &[][..]));
        assert_eq!(bare[1].1, "nautilus", "nothing found keeps the name the error will show");
        // xterm has no folder flag: the folder becomes `$1` of a shell that changes to it.
        let (_, program, args) = bare[2];
        assert_eq!(program, "xterm");
        assert_eq!(args[..3], ["-e", "sh", "-c"]);
        assert!(args[3].starts_with(r#"cd "$1""#));
        let none = choose_outside(Os::Unix, |_| false, Some("  "));
        assert_eq!(none.map(|(_, p, _)| p), ["code", "nautilus", "ptyxis"]);
        assert_eq!(
            choose_outside(Os::Windows, |_| false, None).map(|(_, p, _)| p),
            ["code.cmd", "explorer.exe", "wt.exe"]
        );
    }

    #[test]
    fn wsl_bash_is_never_used() {
        let vars =
            [("PATH", r"C:\Windows\System32;C:\Users\k\AppData\Local\Microsoft\WindowsApps\;")];
        let found = find_shell(W, env(&vars), |p| p.ends_with("bash.exe"));
        assert_eq!(
            found,
            Shell::PowerShell(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe".into())
        );
        assert_eq!(find_shell(Os::Unix, env(&[]), |_| false), Shell::Bash("/bin/bash".into()));
    }

    #[test]
    fn programs_with_spaces_are_quoted_once() {
        assert_eq!(quoted_program(r"C:\Program Files\b.exe"), "\"C:\\Program Files\\b.exe\"");
        assert_eq!(quoted_program(r"C:\b.exe"), r"C:\b.exe");
    }

    #[test]
    fn powershell_has_no_or_operator() {
        assert_eq!(
            powershell_command("claude --resume a || claude --continue || claude"),
            "claude --resume a; if ($LASTEXITCODE -ne 0) { claude --continue; \
             if ($LASTEXITCODE -ne 0) { claude } }"
        );
        assert_eq!(powershell_command("claude"), "claude");
        assert_eq!(powershell_quote("a'b"), "'a''b'");
    }

    #[test]
    fn altgr_types_and_ctrl_alt_is_a_chord() {
        for c in ['@', '\\', '~', '{', '€', '#'] {
            assert!(is_altgr_text(Some(c), true, true, W));
        }
        assert!(!is_altgr_text(Some('v'), true, true, W));
        assert!(!is_altgr_text(Some('@'), true, false, W));
        assert!(!is_altgr_text(None, true, true, W));
        assert!(!is_altgr_text(Some('@'), true, true, Os::Unix));
    }

    #[test]
    fn shift_enter_is_a_line_feed_unless_told_otherwise() {
        assert_eq!(shift_enter(Os::Unix, Some("csi-u")), b"\n");
        assert_eq!(shift_enter(W, None), b"\n");
        assert_eq!(shift_enter(W, Some("csi-u")), b"\x1b[13;2u");
    }

    #[test]
    fn randomness_is_not_zeroes() {
        let mut bytes = [0u8; 32];
        assert!(random(&mut bytes));
        assert_ne!(bytes, [0u8; 32]);
    }
}
