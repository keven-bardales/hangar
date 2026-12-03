//! The prompt hooks Hangar adds to the plain shell a session keeps, so every shell writes the
//! OSC 133 marks `terminal::shell` reads: `A` where the prompt starts, `B` where typing starts,
//! `C` where a command's output starts and `D;<exit code>` when it ends. With them Ctrl+Up and
//! Ctrl+Down jump between prompts, the scrollbar marks failed commands red and the terminal menu
//! can select one command's output. Each hook keeps what the user's own startup files set.

/// Read by the shell a session keeps instead of `~/.bashrc`: the user's file first, then the
/// hooks, so a `PROMPT_COMMAND` or `PS1` set there still runs, with the marks around it.
///
/// `D` is written only when a command ran: `PS0`, printed after a line is read and before it
/// runs, sets `__hangar_ran` through `${:=}`, which runs in the shell itself; the value it
/// prints lands inside the `C` mark, whose extra fields readers ignore. An empty Enter prints
/// no `PS0`, so it adds no command. The prompt function re-wraps `PS1`
/// each time because themes (starship, oh-my-posh) rebuild it in their own `PROMPT_COMMAND`.
///
/// Bash before 4.4, such as the 3.2 macOS ships as `/bin/bash`, has no `PS0`. There a `DEBUG`
/// trap writes `C`, armed when the prompt is drawn and spent on the first command after it; the
/// prompt's own `__hangar_before` spends it without marking, which is what an empty Enter runs.
/// A `DEBUG` trap the user already set is kept, and then that bash gets no `C` or `D`.
pub const BASH: &str = r#"[ -f ~/.bashrc ] && . ~/.bashrc
if [ -z "$__hangar_marks" ]; then
__hangar_marks=1
__hangar_before() {
  local s=$?
  if [ -n "$__hangar_ran" ]; then printf '\033]133;D;%s\007' "$s"; fi
  __hangar_ran=
  return $s
}
__hangar_after() {
  case "$PS1" in
    *'133;B'*) ;;
    *) PS1='\[\033]133;A\007\]'"$PS1"'\[\033]133;B\007\]' ;;
  esac
  __hangar_ready=1
}
PROMPT_COMMAND="__hangar_before;${PROMPT_COMMAND:+$PROMPT_COMMAND;}__hangar_after"
PS0=$'\033]133;C;''${__hangar_ran:=1}'$'\007'"$PS0"
if (( BASH_VERSINFO[0] * 100 + BASH_VERSINFO[1] < 404 )) && [ -z "$(trap -p DEBUG)" ]; then
__hangar_debug() {
  [ -n "$__hangar_ready" ] || return 0
  __hangar_ready=
  case "$BASH_COMMAND" in __hangar_before*) return 0 ;; esac
  __hangar_ran=1
  printf '\033]133;C\007'
}
trap '__hangar_debug' DEBUG
fi
fi
"#;

/// The same marks for zsh, through `precmd` and `preexec`. Hangar starts bash, so this is
/// for a `~/.zshrc`, as `docs/terminal-experience.md` explains.
pub const ZSH: &str = r#"if [[ -z $__hangar_marks ]]; then
__hangar_marks=1
__hangar_precmd() {
  local s=$?
  [[ -n $__hangar_ran ]] && printf '\033]133;D;%s\007' $s
  __hangar_ran=
  [[ $PS1 == *'133;B'* ]] || PS1=$'%{\033]133;A\007%}'"$PS1"$'%{\033]133;B\007%}'
  return $s
}
__hangar_preexec() { __hangar_ran=1; printf '\033]133;C\007'; }
precmd_functions=(__hangar_precmd $precmd_functions)
preexec_functions+=(__hangar_preexec)
fi
"#;

/// Wraps whatever `prompt` the user's profile defined. PowerShell has no hook before a command
/// runs, so there is no `C`: the output is taken to start on the line after the prompt. A
/// command ran when the history grew; a failure reports `$LASTEXITCODE`, or 1 for a cmdlet.
pub const POWERSHELL: &str = r#"if (-not $global:__hangarMarks) {
  $global:__hangarMarks = $true
  $global:__hangarPrompt = $function:prompt
  $global:__hangarLastId = $null
  function global:prompt {
    $ok = $?
    $code = $global:LASTEXITCODE
    $e = [char]27; $a = [char]7
    $last = Get-History -Count 1
    $out = ''
    if ($last -and $last.Id -ne $global:__hangarLastId) {
      $exit = if ($ok) { 0 } elseif ($code) { $code } else { 1 }
      $out += "$e]133;D;$exit$a"
      $global:__hangarLastId = $last.Id
    }
    $global:LASTEXITCODE = $code
    $text = if ($global:__hangarPrompt) { & $global:__hangarPrompt } else { "PS $($PWD.Path)> " }
    "$out$e]133;A$a$text$e]133;B$a"
  }
}
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::shell::{Sequence, scan};

    #[test]
    fn every_hook_keeps_what_the_user_set() {
        assert!(BASH.starts_with("[ -f ~/.bashrc ] && . ~/.bashrc\n"), "the user's file first");
        assert!(BASH.contains(r#"${PROMPT_COMMAND:+$PROMPT_COMMAND;}"#), "appends to theirs");
        assert!(BASH.contains(r#""$PS0""#) && BASH.contains(r#""$PS1""#));
        assert!(ZSH.contains("precmd_functions=(__hangar_precmd $precmd_functions)"));
        assert!(ZSH.contains("preexec_functions+=(__hangar_preexec)"));
        assert!(POWERSHELL.contains("& $global:__hangarPrompt"), "calls their prompt");
        assert!(POWERSHELL.contains("$global:LASTEXITCODE = $code"), "leaves the code as it was");
        for hook in [BASH, ZSH, POWERSHELL] {
            assert!(hook.contains("133;D;") && hook.contains("133;A") && hook.contains("133;B"));
        }
    }

    /// Runs the real bash this machine has (Git Bash on Windows) with the hooks, typing a failing
    /// command, an empty line and a passing one, and reads the marks it wrote.
    #[test]
    fn bash_marks_each_command_and_its_exit_code() {
        bash_marks(BASH, "ps0");
    }

    /// The `DEBUG` trap bash before 4.4 uses, made to run on whatever bash this machine has.
    #[test]
    fn bash_without_ps0_marks_each_command_through_its_debug_trap() {
        let hooks = BASH.replace("< 404 ))", "< 100000 ))").replace("PS0=", "__hangar_no_ps0=");
        assert_ne!(hooks, BASH);
        bash_marks(&hooks, "debug");
    }

    fn bash_marks(hooks: &str, tag: &str) {
        let program = match crate::platform::shell() {
            crate::platform::Shell::Bash(program) => program,
            crate::platform::Shell::PowerShell(_) => return,
        };
        let dir = std::env::temp_dir().join(format!("hangar-marks-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a temporary folder");
        let rc = dir.join("rc");
        // The user's own PROMPT_COMMAND, which must keep running.
        std::fs::write(dir.join(".bashrc"), "PROMPT_COMMAND='printf mine'\n").expect("writes");
        std::fs::write(&rc, hooks).expect("writes the hooks");
        let output = std::process::Command::new(&program)
            .arg("--rcfile")
            .arg(rc.to_string_lossy().replace('\\', "/"))
            .arg("-i")
            .env("HOME", dir.to_string_lossy().replace('\\', "/"))
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .and_then(|mut child| {
                use std::io::Write;
                child.stdin.take().expect("stdin").write_all(b"false\n\ntrue\nexit\n")?;
                child.wait_with_output()
            });
        let _ = std::fs::remove_dir_all(&dir);
        let Ok(output) = output else { return };
        // An interactive bash writes its prompts and PS0 to stderr.
        let bytes = [output.stdout, output.stderr].concat();
        let found = scan(&bytes);
        let marks: Vec<Sequence> = found.iter().map(|(_, s)| s.clone()).collect();
        let ended: Vec<_> = marks
            .iter()
            .filter_map(|s| if let Sequence::Done(c) = s { Some(*c) } else { None })
            .collect();
        let text = String::from_utf8_lossy(&bytes);
        assert_eq!(ended, [Some(1), Some(0)], "the empty line ran nothing: {marks:?} {text:?}");
        // Readline without a terminal (bash 3.2 on macOS) redraws a prompt after a carriage
        // return; a terminal draws that over the same line, so it is not another prompt.
        const PROMPT_MARK: usize = b"\x1b]133;A\x07".len();
        let redrawn = |end: usize| end > PROMPT_MARK && bytes[end - PROMPT_MARK - 1] == b'\r';
        let prompts =
            found.iter().filter(|(end, s)| *s == Sequence::Prompt && !redrawn(*end)).count();
        assert_eq!(prompts, 4, "one prompt per line read: {marks:?} {text:?}");
        assert!(String::from_utf8_lossy(&bytes).contains("mine"), "their PROMPT_COMMAND ran");
    }

    /// Windows PowerShell wraps the prompt the profile defined, marking where it starts and ends.
    #[cfg(windows)]
    #[test]
    fn powershell_marks_the_prompt_it_wraps() {
        let script = format!("function prompt {{ 'MINE> ' }}\n{POWERSHELL}\nprompt");
        let output = std::process::Command::new("powershell.exe")
            .args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", &script])
            .output();
        let Ok(output) = output else { return };
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(text.contains("\x1b]133;A\x07MINE> \x1b]133;B\x07"), "{text:?}");
        assert!(!text.contains("133;D"), "nothing ran yet: {text:?}");
    }
}
