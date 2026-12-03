//! What a session is doing right now, read out of its terminal.
//!
//! The hover card over a session shows the last few lines the agent wrote, so the user can tell
//! what it is busy with, or what it is asking, without opening the session. The terminal is the
//! only place that knows: an agent reports a state through the hooks and nothing else.
//!
//! This module is GTK-free and takes the text as a string, so the filtering below is unit
//! tested against what Claude Code actually draws.

/// The widest a line may be before it is cut, in characters. The card is 420 px wide, which is
/// around 60 monospace characters at the size it draws, and a cut line still says what it is.
const WIDTH: usize = 60;

/// Characters that only draw a frame. A line made of nothing else carries no information.
const FRAME: [char; 24] = [
    '─', '━', '│', '┃', '╭', '╮', '╰', '╯', '┌', '┐', '└', '┘', '├', '┤', '┬', '┴', '┼', '═', '╌',
    '╍', '▌', '▏', '·', '⎯',
];

/// Whether the cursor line is the account question of the `claude` wrapper in `~/.bashrc`,
/// which asks before Claude Code starts and so never reaches a transcript or a hook.
pub fn is_account_prompt(cursor_line: &str) -> bool {
    cursor_line.trim_start().starts_with("Account?")
}

/// How the option of Claude Code's folder trust dialog that trusts the folder starts; in a
/// folder inside a repository it goes on with " and its repository".
const TRUST_YES: &str = "Yes, I trust this folder";

/// How the option it starts on begins; the second form, which a narrow screen wraps, appears
/// when the folder brings permissions of its own.
const TRUST_NO: [&str; 2] = ["No, exit", "No, continue without"];

/// The hint Claude Code draws under the options.
const TRUST_HINT: &str = "Enter to confirm";

/// What Claude Code puts in front of a tool call and its output, never in front of an option.
const TOOL_MARKS: [char; 2] = ['⎿', '●'];

/// The most rows the options of the dialog take, wrapped ones included.
const TRUST_ROWS: usize = 6;

/// The pointer Claude Code draws in front of the highlighted option of a list.
const POINTER: char = '❯';

/// Where the highlight is in Claude Code's folder trust dialog, when the dialog is on screen.
///
/// The dialog is the first thing Claude Code shows in a folder it has not been told to trust,
/// and it starts on "No, exit". Digits do nothing there (`disablePrintableKeybindings` in
/// Claude Code's source), so the only way through is the down arrow, then Enter once the
/// pointer sits on the trusting option.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trust {
    /// The pointer is on "Yes, I trust this folder" (or its longer form): Enter accepts.
    OnYes,
    /// The pointer is elsewhere: the down arrow moves it.
    Elsewhere,
}

/// The trust dialog's state on `screen`, or `None` when the dialog is not there.
///
/// The dialog must be the last thing on screen: its "Yes" and "No" options as the bottom rows,
/// with only the hint and blank rows under them and no tool-output mark on them. Text that
/// quotes the dialog, in a conversation or in a tool's output above another prompt, is not it.
pub fn trust_dialog(screen: &str) -> Option<Trust> {
    let mut rows = screen.lines().rev().filter(|l| !option_text(l).is_empty()).peekable();
    if rows.peek().is_some_and(|l| option_text(l).starts_with(TRUST_HINT)) {
        rows.next();
    }
    let (mut yes, mut no, mut wrap) = (None, false, None);
    for (taken, line) in rows.enumerate() {
        let complete = yes.is_some() && no;
        if taken >= TRUST_ROWS || line.contains(&TOOL_MARKS[..]) {
            break;
        }
        match option_row(line) {
            Some((choice, pointed, column)) => {
                // A row below an option that does not continue its label is something else.
                if wrap.take().is_some_and(|at| at < column) {
                    return None;
                }
                match choice {
                    Choice::Yes => yes = Some(pointed),
                    Choice::No => no = true,
                }
            }
            None if complete => break,
            None if wrap.is_some() || option_text(line).starts_with(POINTER) => return None,
            None => wrap = Some(column_of(line, option_text(line))),
        }
    }
    match (yes, no) {
        (Some(true), true) => Some(Trust::OnYes),
        (Some(false), true) => Some(Trust::Elsewhere),
        _ => None,
    }
}

/// Which option of the trust dialog a row is.
enum Choice {
    Yes,
    No,
}

/// The option a row of the trust dialog shows, whether the pointer is on it, and the column
/// its label starts at; `None` for any other row.
fn option_row(line: &str) -> Option<(Choice, bool, usize)> {
    let text = option_text(line);
    let pointed = text.starts_with(POINTER);
    let label = without_number(text.trim_start_matches(POINTER).trim_start());
    let choice = match label {
        l if l.starts_with(TRUST_YES) => Choice::Yes,
        l if TRUST_NO.iter().any(|no| l.starts_with(no)) => Choice::No,
        _ => return None,
    };
    Some((choice, pointed, column_of(line, label)))
}

/// `label` without the "2. " a numbered list puts in front of it.
fn without_number(label: &str) -> &str {
    let digits = label.len() - label.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    match label[digits..].strip_prefix(". ") {
        Some(rest) if digits > 0 => rest.trim_start(),
        _ => label,
    }
}

/// The column, in characters, where `part`, a slice of `line`, starts.
fn column_of(line: &str, part: &str) -> usize {
    let at = (part.as_ptr() as usize).saturating_sub(line.as_ptr() as usize).min(line.len());
    line.get(..at).map_or(0, |before| before.chars().count())
}

/// What Claude Code prints when "No, exit" was picked in its trust dialog.
const TRUST_REFUSED: &str = "didn't start because this folder isn't trusted";

/// Whether `screen` shows that Claude Code quit because its trust dialog was refused.
pub fn trust_refused(screen: &str) -> bool {
    screen.contains(TRUST_REFUSED)
}

/// Whether a trust dialog is drawn anywhere on `screen`, with or without something under
/// its hint: its options, then the hint, as the last rows of some top part of the screen.
pub fn dialog_drawn(screen: &str) -> bool {
    let rows: Vec<&str> = screen.lines().collect();
    rows.iter().enumerate().any(|(at, row)| {
        option_text(row).starts_with(TRUST_HINT) && trust_dialog(&rows[..=at].join("\n")).is_some()
    })
}

/// A line with the frame and the margin taken off both sides.
fn option_text(line: &str) -> &str {
    let edge = |c: char| FRAME.contains(&c) || c.is_whitespace();
    line.trim_start_matches(edge).trim_end_matches(edge)
}

/// Whether `screen` ends with Claude Code's input box, the only place a first prompt may go.
///
/// The box is a prompt row starting with `>` or the pointer, with a rule or the box's top
/// edge right above it, among the last lines on screen. Nothing else Claude Code draws before
/// it is ready (the welcome banner, the trust dialog, a login screen) has that shape, and a
/// bash prompt or the account question never does.
pub fn input_box_ready(screen: &str) -> bool {
    if dialog_drawn(screen) || trust_dialog(screen).is_some() {
        return false;
    }
    let lines: Vec<&str> =
        screen.lines().map(str::trim_end).filter(|l| !l.trim().is_empty()).collect();
    let tail = &lines[lines.len().saturating_sub(BOTTOM_ROWS)..];
    tail.windows(2).any(|pair| {
        let rule = pair[0].trim();
        let is_rule = rule.chars().count() > 3 && rule.chars().all(|c| FRAME.contains(&c));
        let prompt = pair[1].trim_start_matches(['│', '┃', ' ']);
        is_rule && (prompt.starts_with('>') || prompt.starts_with(POINTER))
    })
}

/// How many non-blank rows at the bottom of the screen the input box is looked for in: the
/// top rule, a few rows of typed text, the bottom rule and up to two rows of hints.
const BOTTOM_ROWS: usize = 8;

/// Lines that are part of the agent's furniture rather than its output.
fn is_furniture(line: &str) -> bool {
    // The prompt marker with nothing typed after it: all that is left of an empty input box
    // once its frame is gone.
    line == ">"
        || line.contains("? for shortcuts")
        || line.starts_with("⏵⏵")
        || line.starts_with("⏸⏸")
        || line.chars().all(|c| c.is_whitespace() || FRAME.contains(&c))
}

/// One terminal line reduced to what is worth reading, or `None` when that is nothing.
///
/// The frame characters go first, because the question an agent asks is drawn inside a box and
/// that question is the whole reason to look at the card.
fn clean(line: &str) -> Option<String> {
    let edge = |c: char| FRAME.contains(&c) || c == ' ';
    let text = line.trim_end().trim_start_matches(edge).trim_end_matches(edge);
    if text.is_empty() || is_furniture(text) {
        return None;
    }
    let mut out: String = text.chars().take(WIDTH).collect();
    if text.chars().count() > WIDTH {
        out.push('…');
    }
    Some(out)
}

/// The last `keep` lines of `text` that say something, oldest first.
pub fn tail(text: &str, keep: usize) -> Vec<String> {
    let mut lines: Vec<String> = text.lines().filter_map(clean).collect();
    if lines.len() > keep {
        lines.drain(..lines.len() - keep);
    }
    lines
}

/// Every line of `text` that says something, whole: the frames and furniture [`tail`] drops
/// go, but nothing is cut to the card's width.
pub fn said(text: &str) -> Vec<String> {
    let edge = |c: char| FRAME.contains(&c) || c == ' ';
    text.lines()
        .map(|line| line.trim_end().trim_start_matches(edge).trim_end_matches(edge))
        .filter(|line| !line.is_empty() && !is_furniture(line))
        .map(str::to_string)
        .collect()
}

/// The same lines as one block, which is what a label takes.
pub fn block(text: &str, keep: usize) -> String {
    tail(text, keep).join("\n")
}

#[cfg(test)]
pub(crate) mod tests {
    #[test]
    fn the_account_question_is_told_apart_from_other_prompts() {
        assert!(super::is_account_prompt("Account? "));
        assert!(super::is_account_prompt("  Account?"));
        assert!(!super::is_account_prompt("alex@laptop:~/code$ "));
        assert!(!super::is_account_prompt("> Which Account? did you mean"));
    }

    use super::*;

    /// Claude Code's folder trust dialog as `hangar read --screen` showed it in a new chat.
    const TRUST: &str = "\
╭─ Accessing workspace: ─────────────────────────────────────────╮
│                                                                │
│ /home/k/hangar-chats/videos-demo-con-playwright                │
│                                                                │
│ Quick safety check: Is this a project you created or one you   │
│ trust? (Like your own code, a well-known open source project,  │
│ or work from your team). If not, take a moment to review       │
│ what's in this folder first.                                   │
│                                                                │
│ Claude Code'll be able to read, edit, and execute files here.  │
│                                                                │
│ ❯ No, exit                                                     │
│   Yes, I trust this folder                                     │
│                                                                │
│ Enter to confirm · Esc to cancel                               │
╰────────────────────────────────────────────────────────────────╯
";

    /// Claude Code ready for a prompt: the welcome, then the empty input box and its hints.
    const READY: &str = "\
 ✻ Welcome to Claude Code!

   /help for help, /status for your current setup

───────────────────────────────────────────────────────────────────
> Try \"fix lint errors\"
───────────────────────────────────────────────────────────────────
  ? for shortcuts                       ⏵⏵ bypass permissions on
";

    #[test]
    fn the_trust_dialog_starts_on_no_and_says_so() {
        assert_eq!(trust_dialog(TRUST), Some(Trust::Elsewhere));
        let moved = TRUST
            .replace("│ ❯ No, exit  ", "│   No, exit  ")
            .replace("│   Yes, I trust this folder  ", "│ ❯ Yes, I trust this folder  ");
        assert_eq!(trust_dialog(&moved), Some(Trust::OnYes));
        let unframed = "Accessing workspace:\n\n  ❯ No, continue without these permissions\n    \
                        Yes, I trust this folder\n";
        assert_eq!(trust_dialog(unframed), Some(Trust::Elsewhere));
    }

    /// The dialog as Claude Code draws it in a worktree whose repository brings its own
    /// settings: no frame, warnings above the options, and a longer trusting option.
    pub(crate) const TRUST_REPOSITORY: &str = "\
 Accessing workspace:
 C:\\Users\\Alex Morgan\\orca\\workspaces\\webapp\\wt-1202-1455
 Quick safety check: Is this a project you created or one you trust? ...
 Claude Code'll be able to read, edit, and execute files here.
 ⚠ This folder pre-approves 17 tool permissions in .claude/settings.json:
   Bash(node scripts/pr-risk.mjs*), ... and 9 more
 ⚠ This folder configures hooks that can run commands without asking, declared in .claude/settings.json
 Trusting this folder loads .claude/settings.json (runs commands).
 Security guide
 This folder is part of the repository at:
 C:/Users/Alex Morgan/code/webapp
 Saying yes trusts that whole repository, including anything added there later, and its settings can run commands.
 ❯ No, exit
   Yes, I trust this folder and its repository
 Enter to confirm · Esc to cancel
";

    #[test]
    fn the_dialog_that_trusts_a_whole_repository_is_the_trust_dialog() {
        assert_eq!(trust_dialog(TRUST_REPOSITORY), Some(Trust::Elsewhere));
        let moved = TRUST_REPOSITORY
            .replace(" ❯ No, exit", "   No, exit")
            .replace("   Yes, I trust this folder and", " ❯ Yes, I trust this folder and");
        assert_eq!(trust_dialog(&moved), Some(Trust::OnYes));
        assert!(!input_box_ready(TRUST_REPOSITORY));
    }

    /// Tool output that quotes the dialog's options above a permission prompt.
    const QUOTED_ABOVE_A_PROMPT: &str = "● Bash(cat README.md)
  ⎿  Setup notes
     ❯ Yes, I trust this folder
       No, exit
 Do you want to proceed?
 ❯ 1. Yes
   2. No
";

    #[test]
    fn the_dialog_is_only_the_last_thing_on_screen() {
        assert_eq!(trust_dialog(QUOTED_ABOVE_A_PROMPT), None);
        let typed_after = format!(
            "{TRUST_REPOSITORY}──────────
> hola
"
        );
        assert_eq!(trust_dialog(&typed_after), None, "a prompt drawn below it");
        let blank_rows = format!(
            "{TRUST_REPOSITORY}


"
        );
        assert_eq!(trust_dialog(&blank_rows), Some(Trust::Elsewhere), "blank rows below");
    }

    #[test]
    fn something_drawn_under_the_dialog_is_never_ready() {
        let under = format!(
            "{TRUST_REPOSITORY}──────────
> 
──────────
"
        );
        assert!(dialog_drawn(&under));
        assert!(!input_box_ready(&under), "an input box under the dialog's hint");
        assert!(dialog_drawn(TRUST_REPOSITORY));
        assert!(!dialog_drawn(READY));
        assert!(!dialog_drawn(QUOTED_ABOVE_A_PROMPT));
    }

    #[test]
    fn numbered_and_wrapped_options_are_still_the_dialog() {
        let numbered = "Accessing workspace:
 ❯ 1. No, exit
   2. Yes, I trust this folder and                         its repository
 Enter to confirm · Esc to cancel
";
        assert_eq!(trust_dialog(numbered), Some(Trust::Elsewhere));
        let wrapped = "│ Accessing workspace:                  │
│                                       │
│ ❯ No, continue without these          │
│   permissions                         │
│   Yes, I trust this folder            │
│                                       │
│ Enter to confirm · Esc to cancel      │
╰───────────────────────────────────────╯
";
        assert_eq!(trust_dialog(wrapped), Some(Trust::Elsewhere));
    }

    #[test]
    fn a_conversation_quoting_the_dialog_is_not_the_dialog() {
        let quoted =
            "● It offers \"Yes, I trust this folder and its repository\" or \"No, exit\".\n";
        assert_eq!(trust_dialog(quoted), None);
        assert_eq!(trust_dialog("  Yes, I trust this folder and its repository\n"), None);
        assert_eq!(trust_dialog(READY), None);
        let quoted = "● The dialog offers \"Yes, I trust this folder\" and \"No, exit\".\n";
        assert_eq!(trust_dialog(quoted), None);
        assert_eq!(trust_dialog("  Yes, I trust this folder\n"), None, "no 'No' option near it");
    }

    #[test]
    fn the_input_box_is_found_only_when_claude_waits_for_a_prompt() {
        assert!(input_box_ready(READY));
        assert!(input_box_ready(WORKING), "the boxed input of older versions");
        assert!(input_box_ready("──────────\n❯ \n──────────\n"), "the pointer as prompt");
        assert!(!input_box_ready(TRUST), "the trust dialog comes first");
        assert!(!input_box_ready("banner\n  Account? \n"), "the wrapper's question");
        assert!(!input_box_ready("alex@laptop:~/hangar-chats/x$ \n"), "a bash prompt");
        assert!(!input_box_ready(""));
        assert!(
            !input_box_ready(" ✻ Welcome to Claude Code!\n\n   /help for help\n"),
            "the banner drawn before the box"
        );
    }

    /// What Claude Code has on screen while it works: output, then its input box, then the hint
    /// row underneath.
    const WORKING: &str = "\
● I'll read the filter first.

● Read(src/view.rs)
  ⎿  Read 530 lines

✻ Pensando… (esc to interrupt)

╭──────────────────────────────────────────────╮
│ >                                            │
╰──────────────────────────────────────────────╯
  ? for shortcuts                ⏵⏵ bypass permissions on
";

    #[test]
    fn keeps_the_output_and_drops_the_frame_and_the_hints() {
        assert_eq!(
            tail(WORKING, 8),
            [
                "● I'll read the filter first.",
                "● Read(src/view.rs)",
                "⎿  Read 530 lines",
                "✻ Pensando… (esc to interrupt)",
            ]
        );
    }

    #[test]
    fn keeps_the_question_drawn_inside_a_box() {
        let asking = "\
╭─ Do you want to proceed? ─────────╮
│ 1. Yes                            │
│ 2. No, and tell Claude what to do  │
╰───────────────────────────────────╯
";
        assert_eq!(
            tail(asking, 6),
            ["Do you want to proceed?", "1. Yes", "2. No, and tell Claude what to do",]
        );
    }

    #[test]
    fn keeps_only_the_last_lines_in_the_order_they_were_written() {
        let text = "uno\ndos\ntres\ncuatro\n";
        assert_eq!(tail(text, 2), ["tres", "cuatro"]);
        assert_eq!(tail(text, 10), ["uno", "dos", "tres", "cuatro"]);
        assert_eq!(block(text, 2), "tres\ncuatro");
    }

    #[test]
    fn a_long_line_is_cut_and_says_so() {
        let long = "x".repeat(WIDTH + 20);
        let cut = &tail(&long, 1)[0];
        assert_eq!(cut.chars().count(), WIDTH + 1);
        assert!(cut.ends_with('…'));

        let exact = "y".repeat(WIDTH);
        assert_eq!(tail(&exact, 1)[0], exact, "a line that fits is not touched");
    }

    #[test]
    fn an_empty_prompt_is_not_a_line_but_a_typed_one_is() {
        assert!(tail("╭────╮\n│ >  │\n╰────╯\n", 5).is_empty());
        assert_eq!(tail("│ > arreglá el filtro │\n", 5), ["> arreglá el filtro"]);
    }

    #[test]
    fn a_screen_with_nothing_on_it_gives_nothing() {
        assert!(tail("", 5).is_empty());
        assert!(tail("\n   \n", 5).is_empty());
        assert!(tail("╭────╮\n│    │\n╰────╯\n", 5).is_empty(), "an empty box is furniture");
        assert_eq!(block("", 5), "");
    }
}
