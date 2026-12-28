//! What Claude Code waits on in its terminal, read so the chat can answer it: a permission for
//! a tool call, a question (`AskUserQuestion`) or a plan to approve (`ExitPlanMode`). The
//! transcript says which tool call has no answer yet; the terminal's screen says what the
//! choices are and which key picks each one, so a click sends exactly the key the terminal
//! offers and nothing is guessed from the tool's name alone.

use hangar_chat::{Speaker, Step, TurnId};

use super::Thread;

/// What the waiting call asks of him.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A tool call that needs his permission to run.
    Approval,
    /// `AskUserQuestion`: one question with options to pick.
    Question,
    /// `ExitPlanMode`: a plan to approve or keep working on.
    Plan,
    /// A numbered dialog on the terminal that no call of the transcript explains, such as a
    /// menu a command opened.
    Terminal,
    /// Claude Code's folder trust dialog, which only the arrows and Enter answer.
    Trust,
}

/// The newest tool call the transcript has no answer for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pending {
    pub kind: Kind,
    pub turn: TurnId,
    pub tool: String,
    /// `Bash(cargo test)`: what the call does, in one line.
    pub summary: String,
    /// The call's arguments as JSON, for the plan's text.
    pub input: String,
}

impl Pending {
    /// What stands for the call when the terminal asks something on its own.
    pub fn terminal(kind: Kind) -> Pending {
        Pending {
            kind,
            turn: TurnId::default(),
            tool: String::new(),
            summary: String::new(),
            input: String::new(),
        }
    }
}

/// One choice of the terminal's numbered list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    /// The key that picks it: its number.
    pub key: char,
    pub label: String,
    /// The line under it, when the list describes its options.
    pub detail: String,
}

/// The question on the terminal's screen and its numbered choices.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asked {
    pub question: String,
    pub choices: Vec<Choice>,
}

/// The answers the permission buttons give.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// "Permitir": this call only.
    Allow,
    /// "Permitir en esta sesión": this call and the ones like it until the session ends.
    Session,
    /// "Rechazar".
    Deny,
}

/// The newest tool call with no answer, if nothing he said came after it.
pub fn pending(thread: &Thread) -> Option<Pending> {
    for view in thread.turns.iter().rev() {
        if view.turn.speaker == Speaker::User && view.harness.is_none() {
            return None;
        }
        let tool = view.turn.steps.iter().rev().find_map(|step| match step {
            Step::Tool(tool) => Some(tool),
            Step::Thinking(_) => None,
        });
        let Some(tool) = tool else { continue };
        if !tool.result.is_empty() {
            return None;
        }
        let kind = match tool.name.as_str() {
            "AskUserQuestion" => Kind::Question,
            "ExitPlanMode" => Kind::Plan,
            _ => Kind::Approval,
        };
        return Some(Pending {
            kind,
            turn: view.id,
            tool: tool.name.clone(),
            summary: tool.summary.clone(),
            input: tool.input.clone(),
        });
    }
    None
}

/// The plan an `ExitPlanMode` call proposes, from its arguments.
pub fn plan_text(input: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(input).ok()?;
    let plan = value.get("plan")?.as_str()?.trim();
    (!plan.is_empty()).then(|| plan.to_string())
}

/// A screen row without the box Claude Code draws around its prompts or the pointer at the
/// highlighted choice.
fn clean(line: &str) -> &str {
    let frame = |c: char| matches!(c, '│' | '┃' | '║' | '|') || c.is_whitespace();
    let line = line.trim_matches(frame);
    line.trim_start_matches(['❯', '>', '›', '▶']).trim()
}

/// `3. No, and tell Claude…` as its number and its text.
fn option(line: &str) -> Option<(u32, &str)> {
    let digits = line.find(|c: char| !c.is_ascii_digit())?;
    if digits == 0 || digits > 2 {
        return None;
    }
    let rest = line[digits..].strip_prefix('.')?;
    let label = rest.strip_prefix(' ')?.trim();
    (!label.is_empty()).then(|| (line[..digits].parse().ok()).map(|n| (n, label)))?
}

/// Whether a row is only box drawing, which no question is.
fn border(line: &str) -> bool {
    line.chars().all(|c| matches!(c, '─' | '━' | '╭' | '╮' | '╰' | '╯' | '┌' | '┐' | '└' | '┘'))
}

/// The newest numbered list on the screen, from its "1." down, with the line above it as its
/// question; `None` unless it has at least two choices numbered in order.
pub fn read(lines: &[String]) -> Option<Asked> {
    let cleaned: Vec<&str> = lines.iter().map(|l| clean(l)).collect();
    let first = cleaned.iter().rposition(|l| option(l).is_some_and(|(n, _)| n == 1))?;
    let mut choices: Vec<Choice> = Vec::new();
    for line in &cleaned[first..] {
        match option(line) {
            Some((n, label)) if n as usize == choices.len() + 1 && n <= 9 => {
                let key = char::from_digit(n, 10)?;
                choices.push(Choice { key, label: label.to_string(), detail: String::new() });
            }
            Some(_) => break,
            None if line.is_empty() || border(line) => {}
            None => {
                // A line between two choices describes the one above it.
                if let Some(last) = choices.last_mut().filter(|c| c.detail.is_empty()) {
                    last.detail = line.to_string();
                }
            }
        }
    }
    // A detail after the last choice is the list's footer ("Esc to cancel"), not a choice's.
    if let Some(last) = choices.last_mut() {
        let after = cleaned[first..].iter().rposition(|l| option(l).is_some());
        let tail = after.map(|at| &cleaned[first + at + 1..]).unwrap_or_default();
        if tail.iter().any(|l| *l == last.detail) {
            last.detail.clear();
        }
    }
    if choices.len() < 2 {
        return None;
    }
    let question = cleaned[..first]
        .iter()
        .rev()
        .find(|l| !l.is_empty() && !border(l))
        .map(|l| l.to_string())
        .unwrap_or_default();
    Some(Asked { question, choices })
}

/// The key of the choice that gives `answer`, read from the choices' words: Claude Code's
/// permission list is "Yes", "Yes, and don't ask again…" or "Yes, allow all edits during this
/// session", and "No, and tell Claude what to do differently".
pub fn key_for(asked: &Asked, answer: Answer) -> Option<char> {
    let lower = |c: &Choice| c.label.to_lowercase();
    let yes = |c: &Choice| {
        let l = lower(c);
        l.starts_with("yes") || l.starts_with("sí") || l.starts_with("si,") || l == "si"
    };
    let lasting = |c: &Choice| {
        let l = lower(c);
        ["don't ask again", "always", "during this session", "this session", "auto-accept"]
            .iter()
            .any(|w| l.contains(w))
    };
    let no = |c: &Choice| {
        let l = lower(c);
        l.starts_with("no") || l.starts_with("reject") || l.starts_with("deny")
    };
    let found = match answer {
        Answer::Allow => asked
            .choices
            .iter()
            .find(|c| yes(c) && !lasting(c))
            .or_else(|| asked.choices.iter().find(|c| yes(c))),
        Answer::Session => asked.choices.iter().find(|c| yes(c) && lasting(c)),
        Answer::Deny => asked.choices.iter().find(|c| no(c)),
    };
    found.map(|c| c.key)
}

/// The choice that `key` picks, when the screen still offers it with the same words.
pub fn still_offered<'a>(asked: &'a Asked, key: char, label: &str) -> Option<&'a Choice> {
    asked.choices.iter().find(|c| c.key == key && c.label == label)
}

/// What the chat typed into Claude Code's prompt for one message, to find it again in the
/// input box: the start of his words and the names of the files pasted after them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Typed {
    /// His words as sent, to find the bubble that waits on them.
    pub said: String,
    /// The first [`START`] characters of his words without whitespace, since the box wraps
    /// a long message over several rows.
    pub start: String,
    /// File names of the pictures pasted after the words, which Claude Code turns into
    /// `[Image #N]` once it has read them.
    pub pictures: Vec<String>,
    /// File names of the other files, typed as `@"path"` mentions.
    pub files: Vec<String>,
    /// How many long pastes went after the words, which Claude Code folds to
    /// `[Pasted text #N]`.
    pub pasted: usize,
    /// The marks the box held before this send typed anything.
    pub before: Marks,
    /// When the message was sent, which names its bubble among others with the same words.
    pub sent_at: u64,
}

/// How many `[Image #N]` and `[Pasted text #N]` marks a box holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    pub images: usize,
    pub pastes: usize,
}

/// The marks in the input box on screen; none when no box is on screen.
pub fn marks(lines: &[String]) -> Marks {
    let held = input_box(lines).unwrap_or_default();
    Marks { images: held.matches(IMAGE).count(), pastes: held.matches(PASTED).count() }
}

/// How much of the start of a message is looked for in the box: enough to tell it from
/// other text, short enough that the box shows it whole.
const START: usize = 32;

/// The shortest message on one line that Claude Code may fold to `[Pasted text #N]`: it reads
/// a long burst of typed text as a paste.
const FOLDS_FROM: usize = 200;

/// The marks Claude Code puts in its prompt for a folded paste and a read picture.
const PASTED: &str = "[Pastedtext#";
const IMAGE: &str = "[Image#";

impl Typed {
    pub fn new(said: &str, pictures: Vec<String>, files: Vec<String>) -> Typed {
        let start = squeezed(said).chars().take(START).collect();
        Typed {
            said: said.to_string(),
            start,
            pictures,
            files,
            pasted: 0,
            before: Marks::default(),
            sent_at: 0,
        }
    }
}

/// Text without whitespace, so a message wrapped over rows compares with what was sent.
fn squeezed(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

/// A row drawn as one of the input box's rules: a plain `─` line, never a dialog's corners.
fn plain_rule(line: &str) -> bool {
    let line = line.trim();
    if line.chars().count() >= 10 && line.chars().all(|c| c == '─') {
        return true;
    }
    // Claude Code writes the conversation's name into the rule: "──── Name ─".
    let lead = line.chars().take_while(|c| *c == '─').count();
    lead >= 10 && line.ends_with(" ─")
}

/// The rows of Claude Code's input box, its prompt row first; `None` when the screen does
/// not end with that box. The box is the last block on screen: two plain rules with a prompt
/// row first between them, and only a few footer rows under the bottom one.
fn box_rows(lines: &[String]) -> Option<Vec<String>> {
    let rows: Vec<&str> = lines.iter().map(|l| l.trim_end()).filter(|l| !l.is_empty()).collect();
    let bottom = rows.iter().rposition(|l| plain_rule(l))?;
    if !rows[bottom + 1..].iter().all(|l| footer(l)) {
        return None;
    }
    let top = rows[..bottom].iter().rposition(|l| plain_rule(l))?;
    let inside = &rows[top + 1..bottom];
    let first = inside.first()?.trim_start();
    // The prompt mark opens the box; a pointer on any later row is a menu's selection.
    let menu = inside[1..].iter().any(|l| pointed_choice(l));
    ((first.starts_with('❯') || first.starts_with('>')) && !menu)
        .then(|| inside.iter().map(|l| l.to_string()).collect())
}

/// A row Claude Code may draw under its input box: hints, the mode and status lines, or a
/// `/` or `@` completion list. A dialog's frame or its choices never are.
fn footer(line: &str) -> bool {
    let line = line.trim();
    let framed = line.starts_with(['│', '┃', '╭', '╰', '┌', '└']);
    !framed && !pointed_choice(line) && option(clean(line)).is_none()
}

/// A numbered choice with the selection pointer on it, as `❯ 1. Yes`.
fn pointed_choice(line: &str) -> bool {
    let line = line.trim_start_matches(['│', '┃', ' ']);
    line.starts_with(['❯', '›', '▶']) && option(clean(line)).is_some()
}

/// The box's text, joined without whitespace and the prompt mark, when Enter is safe to press
/// on it: no trust dialog on screen and no selected choice (a permission, a question, a menu)
/// in or under the box. His own numbered list in the box and a list in the conversation above
/// it do not count.
fn input_box(lines: &[String]) -> Option<String> {
    if hangar_core::context::trust_dialog(&lines.join("\n")).is_some() {
        return None;
    }
    let rows = box_rows(lines)?;
    let first = rows.first()?.trim_start();
    let first = first.strip_prefix('❯').or_else(|| first.strip_prefix('>')).unwrap_or(first);
    Some(squeezed(first) + &rows[1..].iter().map(|l| squeezed(l)).collect::<String>())
}

/// Whether the box starts with what `typed` sent: the start of his words, or, with none, the
/// fold of a paste or a picture this send added, or a picture's path Claude Code left as text.
fn starts_with_sent(held: &str, typed: &Typed) -> bool {
    // Claude Code leaves a picture it could not read, or read after the Enter, as its path.
    if typed.pictures.iter().any(|name| quoted_path(held, name)) {
        return true;
    }
    if !typed.start.is_empty() {
        // Claude Code folds a message with line breaks, and a long one typed in one burst.
        let foldable = typed.said.contains('\n') || typed.said.chars().count() >= FOLDS_FROM;
        let folded = foldable && held.starts_with(PASTED);
        return held.starts_with(&typed.start) || folded;
    }
    // Only as many new marks as this send added: more means his own pastes are in the box.
    let added = |mark: &str, before: usize, sent: usize| {
        let new = held.matches(mark).count().saturating_sub(before);
        held.starts_with(mark) && new > 0 && new <= sent
    };
    added(IMAGE, typed.before.images, typed.pictures.len())
        || added(PASTED, typed.before.pastes, typed.pasted)
}

/// Whether the box starts with a quoted path to the file `name`, as Claude Code leaves a
/// picture it could not read.
fn quoted_path(held: &str, name: &str) -> bool {
    let Some(quote) = held.chars().next().filter(|c| *c == '"' || *c == '\'') else {
        return false;
    };
    let path = held[1..].split(quote).next().unwrap_or_default();
    path.ends_with(&squeezed(name))
}

/// Whether the box shows everything `typed` sent, so the Enter that submits it reads as its
/// own key: his words at its start, each file by its name, each paste folded and each picture
/// by its name or, once Claude Code has read it, by an `[Image #N]` this send added.
pub fn echoed(lines: &[String], typed: &Typed) -> bool {
    let Some(held) = input_box(lines) else { return false };
    let words = typed.start.is_empty() || starts_with_sent(&held, typed);
    let named = |name: &String| held.contains(&squeezed(name));
    let files = typed.files.iter().all(named);
    let unread = typed.pictures.iter().filter(|name| !named(name)).count();
    let images = held.matches(IMAGE).count().saturating_sub(typed.before.images);
    let pastes = held.matches(PASTED).count().saturating_sub(typed.before.pastes);
    let something = !held.is_empty();
    something && words && files && pastes >= typed.pasted && images >= unread
}

/// Whether the box still starts with what `typed` sent after Enter. `None` when Enter must
/// not be pressed: no box on screen, a dialog or menu open, or a `/` or `@` completion.
pub fn unsent(lines: &[String], typed: &Typed) -> Option<bool> {
    let held = input_box(lines)?;
    if held.starts_with('/') || held.starts_with('@') {
        return None;
    }
    Some(!held.is_empty() && starts_with_sent(&held, typed))
}

/// Whether Claude Code's input box is on screen and takes what is typed: the last block, with
/// no trust dialog, permission or menu in its place.
pub fn ready(lines: &[String]) -> bool {
    input_box(lines).is_some()
}

/// Whether a dialog took the input box's place, so anything typed would answer it: the
/// folder's trust dialog, or a numbered list with the pointer on a choice and no box under it.
pub fn blocked(lines: &[String]) -> bool {
    if trust(lines).is_some() {
        return true;
    }
    box_rows(lines).is_none() && lines.iter().any(|l| pointed_choice(l))
}

/// What a dialog that took the input box's place asks, with its numbered choices. `None`
/// when the box is on screen, or when the dialog has no numbered list to answer.
pub fn dialog(lines: &[String]) -> Option<Asked> {
    // The trust dialog ignores digits, so its choices cannot be picked by their number.
    if trust(lines).is_some() || !blocked(lines) {
        return None;
    }
    let asked = read(lines)?;
    // The pointer sits on one of this list's choices: a list in the conversation has none.
    let on = |row: &String, choice: &Choice| {
        pointed_choice(row) && option(clean(row)).is_some_and(|(_, label)| label == choice.label)
    };
    asked.choices.iter().any(|choice| lines.iter().any(|row| on(row, choice))).then_some(asked)
}

/// Where the pointer is in the folder's trust dialog, when that dialog is on screen.
pub fn trust(lines: &[String]) -> Option<hangar_core::context::Trust> {
    hangar_core::context::trust_dialog(&lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(text: &str) -> Vec<String> {
        text.lines().map(str::to_string).collect()
    }

    const BASH: &str = "╭──────────────────────────────────────╮
│ Bash command                          │
│                                       │
│   cargo test                          │
│   Run the tests                       │
│                                       │
│ Do you want to proceed?               │
│ ❯ 1. Yes                              │
│   2. Yes, and don't ask again for cargo test commands in /w/x │
│   3. No, and tell Claude what to do differently (esc) │
╰──────────────────────────────────────╯";

    /// Claude Code writes the conversation's name into the top rule of its input box.
    const NAMED_BOX: &str = "\
✻ Worked for 22m 8s · done 12:01 PM · 29 messages hidden (/focus to show)
                                                             context 35% [-]

──────────────────────────────────────────────── Feedback visual y pacientes ─
❯ pushea y publica los cambios porfavor
──────────────────────────────────────────────────────────────────────────────";

    #[test]
    fn a_box_whose_top_rule_carries_the_conversation_name_still_takes_the_message() {
        let lines = screen(NAMED_BOX);
        let typed = Typed::new("pushea y publica los cambios porfavor", Vec::new(), Vec::new());
        assert!(ready(&lines), "the box is on screen");
        assert!(echoed(&lines, &typed), "the message shows in it, so Enter goes");
        assert_eq!(
            unsent(&lines, &typed),
            Some(true),
            "Retry presses Enter instead of typing it again"
        );
        let empty = NAMED_BOX.replace("pushea y publica los cambios porfavor", "");
        assert_eq!(unsent(&screen(&empty), &typed), Some(false), "once it went the box is empty");
    }

    #[test]
    fn a_permission_prompt_reads_as_its_question_and_numbered_choices() {
        let asked = read(&screen(BASH)).expect("a prompt is on screen");
        assert_eq!(asked.question, "Do you want to proceed?");
        assert_eq!(asked.choices.len(), 3);
        assert_eq!(asked.choices[0].label, "Yes");
        assert_eq!(key_for(&asked, Answer::Allow), Some('1'));
        assert_eq!(key_for(&asked, Answer::Session), Some('2'));
        assert_eq!(key_for(&asked, Answer::Deny), Some('3'));
    }

    #[test]
    fn an_edit_prompt_finds_its_session_choice_by_its_words() {
        let asked = read(&screen(
            "Do you want to make this edit to a.rs?\n❯ 1. Yes\n  2. Yes, allow all edits during this session (shift+tab)\n  3. No, and tell Claude what to do differently (esc)",
        ))
        .expect("read");
        assert_eq!(key_for(&asked, Answer::Session), Some('2'));
        assert_eq!(key_for(&asked, Answer::Allow), Some('1'));
    }

    #[test]
    fn a_question_keeps_each_options_description_and_drops_the_footer() {
        let asked = read(&screen(
            "☐ Color\n\n¿Qué color usamos?\n\n❯ 1. Azul\n     El de los botones\n  2. Negro\n     El fondo\n  3. Type something.\n\nEnter to select · ↑/↓ to navigate · Esc to cancel",
        ))
        .expect("read");
        assert_eq!(asked.question, "¿Qué color usamos?");
        assert_eq!(asked.choices[0].detail, "El de los botones");
        assert_eq!(asked.choices[1].detail, "El fondo");
        assert_eq!(asked.choices[2].detail, "", "the footer is no choice's description");
    }

    #[test]
    fn no_list_or_a_single_item_is_no_prompt() {
        assert_eq!(read(&screen("> hola\n  ⏵⏵ accept edits on")), None);
        assert_eq!(read(&screen("Pasos:\n1. Compilar")), None);
        let asked = read(&screen(BASH)).expect("read");
        assert!(still_offered(&asked, '1', "Yes").is_some());
        assert!(still_offered(&asked, '1', "No").is_none(), "a changed prompt is not answered");
    }

    #[test]
    fn a_plan_is_read_from_the_calls_arguments() {
        assert_eq!(
            plan_text(r#"{"plan":"1. Leer\n2. Cambiar"}"#).as_deref(),
            Some("1. Leer\n2. Cambiar")
        );
        assert_eq!(plan_text("{}"), None);
    }

    const RULE: &str = "────────────────────────────────────────";

    fn boxed(above: &[&str], inside: &[&str]) -> Vec<String> {
        let mut rows: Vec<String> = above.iter().map(|r| r.to_string()).collect();
        rows.push(RULE.into());
        rows.extend(inside.iter().map(|r| r.to_string()));
        rows.push(RULE.into());
        rows.push("  ? for shortcuts".into());
        rows
    }

    const SAID: &str = "podrias porfavor rapidamente subir a webapp un cambio para renombrar la \
                        skill de ship please a ship-webapp porque no esta funcionando";

    #[test]
    fn a_short_message_left_inline_in_the_box_is_unsent() {
        let typed = Typed::new(SAID, vec![], vec![]);
        let screen = boxed(&["⏺ listo"], &[&format!("❯ {SAID}")]);
        assert_eq!(unsent(&screen, &typed), Some(true));
        assert!(echoed(&screen, &typed));
    }

    #[test]
    fn a_long_message_wrapped_over_rows_is_found_in_the_box() {
        let typed = Typed::new(SAID, vec![], vec![]);
        let screen = boxed(
            &[],
            &[
                "❯ podrias porfavor rapidamente subir a konn",
                "  ek un cambio para renombrar la skill",
            ],
        );
        assert_eq!(unsent(&screen, &typed), Some(true));
        assert!(echoed(&screen, &typed));
    }

    #[test]
    fn a_submitted_message_above_an_empty_box_is_sent() {
        let typed = Typed::new(SAID, vec![], vec![]);
        let screen = boxed(&[&format!("> {SAID}"), "⏺ Voy"], &["❯ "]);
        assert_eq!(unsent(&screen, &typed), Some(false), "his words above the box do not count");
        assert!(!echoed(&screen, &typed));
        assert_eq!(unsent(&["⏺ sin caja".to_string()], &typed), None, "no box, no answer");
    }

    #[test]
    fn a_picture_counts_by_its_path_or_its_image_mark() {
        let typed = Typed::new("mira esto", vec!["1796250335744.png".into()], vec![]);
        let reading = boxed(&[], &["❯ mira esto"]);
        assert!(!echoed(&reading, &typed), "Claude Code still reads the picture");
        assert!(echoed(&boxed(&[], &["❯ mira esto [Image #1]"]), &typed));
        let path = r#"❯ "C:\Users\K B\Hangar\state\clips\1796250335744.png""#;
        let left = boxed(&[], &[path]);
        assert_eq!(unsent(&left, &typed), Some(true), "the path alone is still unsent");
        let only = Typed::new("", vec!["1796250335744.png".into()], vec![]);
        assert!(echoed(&boxed(&[], &["❯ [Image #1]"]), &only));
    }

    #[test]
    fn a_long_message_on_one_line_folded_by_claude_code_is_still_his_words() {
        let said = "revisa el buscador de pantallas del menu lateral ".repeat(12);
        let typed = Typed::new(said.trim(), vec!["shot.png".into()], vec![]);
        let screen = boxed(&[], &["❯ [Pasted text #1]irlo trabajando [Image #2]"]);
        assert!(echoed(&screen, &typed), "Enter goes once the folded message is in the box");
        assert_eq!(unsent(&screen, &typed), Some(true), "and is pressed again if it stays");
        let short = Typed::new("hola", vec![], vec![]);
        assert!(!echoed(&boxed(&[], &["❯ [Pasted text #1]"]), &short), "his own paste");
    }

    #[test]
    fn a_folded_paste_is_unsent_and_counts_as_his_words() {
        let typed = Typed::new("uno\ndos\ntres", vec![], vec![]);
        let screen = boxed(&[], &["❯ [Pasted text #1 +3 lines]"]);
        assert_eq!(unsent(&screen, &typed), Some(true));
        assert!(echoed(&screen, &typed));
    }

    #[test]
    fn a_boxed_permission_dialog_naming_the_file_is_no_input_box() {
        let typed = Typed::new("arregla este archivo", vec![], vec!["report.md".into()]);
        let dialog = screen(
            "╭──────────────────────────────────────╮
│ Edit file                             │
│ report.md                             │
│ Do you want to make this edit?        │
│ ❯ 1. Yes                              │
│   2. No                               │
╰──────────────────────────────────────╯",
        );
        assert_ne!(unsent(&dialog, &typed), Some(true), "Enter here would approve the edit");
        assert!(!echoed(&dialog, &typed));
    }

    #[test]
    fn a_dialog_under_one_rule_does_not_pair_with_a_box_above_it() {
        let typed = Typed::new("rm -rf build", vec![], vec![]);
        let rows = screen(&format!(
            "╭───────────────────────────╮
│ Welcome to Claude Code    │
╰───────────────────────────╯
> rm -rf build
⏺ Bash(rm -rf build)
{RULE}
 Bash command
   rm -rf build
 Do you want to proceed?
 ❯ 1. Yes
   2. No
 Esc to cancel"
        ));
        assert_ne!(unsent(&rows, &typed), Some(true), "Enter here would run rm");
        assert!(!echoed(&rows, &typed));
    }

    #[test]
    fn a_choice_list_or_the_trust_dialog_inside_the_rules_blocks_enter() {
        let typed = Typed::new("hola", vec![], vec![]);
        let menu = boxed(&[], &["❯ hola", "❯ 1. Yes", "  2. No"]);
        assert_eq!(unsent(&menu, &typed), None, "a pointer on a later row is a menu");
        let trust = screen(
            "Do you trust the files in this folder?\n❯ 1. Yes, proceed\n  2. No, exit\nEnter to confirm · Esc to exit",
        );
        assert_eq!(unsent(&trust, &typed), None);
    }

    #[test]
    fn a_short_message_matches_only_at_the_start_of_the_box() {
        let typed = Typed::new("ok", vec![], vec![]);
        let other = boxed(&[], &["❯ ahora revisa el lookup"]);
        assert_eq!(unsent(&other, &typed), Some(false), "his own draft is not this message");
        assert!(!echoed(&other, &typed));
    }

    #[test]
    fn marks_already_in_the_box_before_the_send_do_not_count() {
        let his = boxed(&[], &["❯ [Pasted text #1 +40 lines]"]);
        let mut typed = Typed::new("", vec![], vec![]);
        typed.pasted = 1;
        typed.before = marks(&his);
        assert!(!echoed(&his, &typed), "our paste has not shown yet");
        assert_eq!(unsent(&his, &typed), Some(false), "his paste is not ours to submit");
        let both = boxed(&[], &["❯ [Pasted text #1 +40 lines][Pasted text #2 +30 lines]"]);
        assert!(echoed(&both, &typed));
    }

    #[test]
    fn an_open_slash_or_file_completion_gets_no_retry() {
        let typed = Typed::new("/compact", vec![], vec![]);
        assert_eq!(unsent(&boxed(&[], &["❯ /compact"]), &typed), None);
        let typed = Typed::new("@src", vec![], vec![]);
        assert_eq!(unsent(&boxed(&[], &["❯ @src"]), &typed), None);
    }

    #[test]
    fn a_box_that_is_not_the_last_block_on_screen_is_not_read() {
        let typed = Typed::new("hola", vec![], vec![]);
        let mut rows = boxed(&[], &["❯ hola"]);
        rows.extend([" Do you want to proceed?".into(), " ❯ 1. Yes".into(), "   2. No".into()]);
        assert_eq!(unsent(&rows, &typed), None, "a dialog drawn under the box");
        let mut rows = boxed(&[], &["❯ hola"]);
        rows.extend(["│ Edit file │".into()]);
        assert_eq!(unsent(&rows, &typed), None, "a framed block under the box");
    }

    #[test]
    fn a_completion_list_under_the_box_still_lets_the_message_through() {
        let typed = Typed::new("/compact", vec![], vec![]);
        let mut rows = boxed(&[], &["❯ /compact"]);
        rows.extend([
            "  /compact     Clear conversation history but keep a summary in context".into(),
            "  /config      Open config panel".into(),
            "  /context     Visualize current context usage as a colored grid".into(),
            "  /cost        Show the total cost and duration of the current session".into(),
        ]);
        assert!(echoed(&rows, &typed));
    }

    #[test]
    fn his_own_numbered_list_in_the_box_is_his_message_not_a_menu() {
        let typed = Typed::new("haz esto:\n1. compila\n2. prueba", vec![], vec![]);
        let inline = boxed(&[], &["❯ haz esto:", "  1. compila", "  2. prueba"]);
        assert!(echoed(&inline, &typed));
        assert_eq!(unsent(&inline, &typed), Some(true));
        let typed = Typed::new("1. compila\n2. prueba", vec![], vec![]);
        let first = boxed(&[], &["❯ 1. compila", "  2. prueba"]);
        assert!(echoed(&first, &typed));
        assert_eq!(unsent(&first, &typed), Some(true));
    }

    #[test]
    fn a_footer_taller_than_three_rows_is_still_a_footer() {
        let typed = Typed::new("hola", vec![], vec![]);
        let mut rows = boxed(&[], &["❯ hola"]);
        rows.extend([
            "  ⏵⏵ accept edits on (shift+tab to cycle)".into(),
            "  main · Opus · ctx 41%".into(),
            "  $0.42 · 12m".into(),
        ]);
        assert!(echoed(&rows, &typed));
    }

    /// The bottom of an idle Claude Code screen as Hangar's terminal holds it, with the
    /// words replaced: the status rows, a blank row, then the box with nothing typed.
    fn idle_screen(typed_row: &str) -> Vec<String> {
        let rule = "─".repeat(150);
        let mut rows = screen(
            "  - una nota sobre el archivo del cliente\n\n✻ Worked for 1m 21s · done at 6:05 PM · 12 tool uses (/tasks to view)\n                                                                  Context 17% [-]\n",
        );
        rows.extend([rule.clone(), typed_row.to_string(), rule]);
        rows
    }

    #[test]
    fn a_real_idle_screen_reads_as_an_empty_box_and_then_as_the_message() {
        let typed = Typed::new("hola", vec![], vec![]);
        assert_eq!(unsent(&idle_screen("❯"), &typed), Some(false));
        assert!(echoed(&idle_screen("❯ hola"), &typed));
    }

    /// The trust dialog as a session in a new folder shows it.
    fn trust_screen() -> Vec<String> {
        screen(
            " Is this a project you trust?\n\n ❯ 1. Yes, I trust this folder\n   2. No, exit\n\n \
             Enter to confirm · Esc to cancel",
        )
    }

    /// A menu a command opened between the input box's rules.
    fn menu_screen() -> Vec<String> {
        boxed(&[], &[" Select model", " ❯ 1. Default", "   2. Sonnet"])
    }

    #[test]
    fn a_dialog_in_the_boxs_place_blocks_typing() {
        let trust = trust_screen();
        assert!(blocked(&trust) && !ready(&trust), "typing here would answer it");
        let menu = menu_screen();
        assert!(blocked(&menu) && !ready(&menu), "a menu between the rules is no input box");
    }

    #[test]
    fn a_numbered_list_above_the_input_box_blocks_nothing() {
        let answered = boxed(&["❯ 1. primero esto", "⏺ 1. Uno", "  2. Dos"], &["❯ "]);
        assert!(ready(&answered) && !blocked(&answered));
        let starting = screen("Claude Code v2.1.337\n  cargando…");
        assert!(!ready(&starting) && !blocked(&starting), "no box yet, and nothing asked");
    }

    #[test]
    fn a_dialog_reads_as_its_choices_unless_only_the_arrows_answer_it() {
        let trust = trust_screen();
        assert_eq!(super::trust(&trust), Some(hangar_core::context::Trust::OnYes));
        assert_eq!(dialog(&trust), None, "its numbers pick nothing: it has its own buttons");
        let asked = dialog(&menu_screen()).expect("the menu's choices");
        let labels: Vec<&str> = asked.choices.iter().map(|c| c.label.as_str()).collect();
        assert_eq!(labels, ["Default", "Sonnet"]);
        let answered = boxed(&["❯ 1. primero esto", "⏺ 1. Uno", "  2. Dos"], &["❯ "]);
        assert_eq!(dialog(&answered), None, "the box is there to type in");
    }

    #[test]
    fn his_own_picture_marks_beyond_this_send_get_no_retry() {
        let typed = Typed::new("", vec!["1796250335744.png".into()], vec![]);
        let more = boxed(&[], &["❯ [Image #1] [Image #2]"]);
        assert_eq!(unsent(&more, &typed), Some(false), "a mark this send did not add");
        assert_eq!(unsent(&boxed(&[], &["❯ [Image #1]"]), &typed), Some(true));
    }
}
