//! The numbered question an agent has on its terminal, such as a permission or a choice, read
//! so the phone can show it as buttons.

/// What the agent asks and the answers its menu offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    /// The line above the options; empty when there is none.
    pub text: String,
    pub options: Vec<Choice>,
}

/// One row of the menu. Typing its digit picks it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub digit: u8,
    pub label: String,
}

/// The marks Claude Code and Codex put on the row the menu is on.
const POINTERS: [char; 2] = ['❯', '›'];

/// How many rows may follow the last option: its description and the menu's hints. With more
/// under it, the list is something said earlier.
const ROWS_BELOW: usize = 5;

/// The question at the end of `screen`, or `None` when nothing is asked with numbers.
///
/// The pointer is what tells a menu from a numbered list in an answer: a list has none.
pub fn question(screen: &str) -> Option<Question> {
    let rows: Vec<&str> = screen.lines().collect();
    let mut start = 0;
    let mut last = 0;
    let mut pointed = false;
    let mut options: Vec<Choice> = Vec::new();
    for (at, row) in rows.iter().enumerate() {
        let Some((digit, label, here)) = option(row) else { continue };
        if digit == 1 {
            options.clear();
            pointed = false;
            start = at;
        } else if options.last().is_none_or(|o| o.digit + 1 != digit) {
            continue;
        }
        pointed |= here;
        last = at;
        options.push(Choice { digit, label: label.to_string() });
    }
    let below = rows.iter().skip(last + 1).filter(|row| !row.trim().is_empty()).count();
    if options.len() < 2 || !pointed || below > ROWS_BELOW {
        return None;
    }
    let text = rows[..start].iter().rev().map(|row| bare(row)).find(|row| !row.is_empty());
    Some(Question { text: text.unwrap_or_default().to_string(), options })
}

/// A row without the box drawn around it.
fn bare(row: &str) -> &str {
    row.trim_matches(|c: char| c.is_whitespace() || ('\u{2500}'..='\u{257F}').contains(&c))
}

fn option(row: &str) -> Option<(u8, &str, bool)> {
    let row = bare(row);
    let text = row.trim_start_matches(POINTERS).trim_start();
    let (digit, label) = text.split_once(". ")?;
    let digit: u8 = digit.parse().ok().filter(|d| (1..=9).contains(d))?;
    let label = label.trim();
    (!label.is_empty()).then_some((digit, label, row.starts_with(POINTERS)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(question: &Question) -> Vec<&str> {
        question.options.iter().map(|o| o.label.as_str()).collect()
    }

    #[test]
    fn a_permission_is_read_with_its_question_and_answers() {
        let screen = "Bash command\nnpm publish --dry-run\nDo you want to proceed?\n\
                      ❯ 1. Yes\n  2. Yes, and don't ask again\n  3. No\n\
                      Esc to cancel · Tab to amend";
        let asked = question(screen).unwrap();
        assert_eq!(asked.text, "Do you want to proceed?");
        assert_eq!(labels(&asked), ["Yes", "Yes, and don't ask again", "No"]);
        assert_eq!(asked.options[2].digit, 3);
    }

    #[test]
    fn an_option_keeps_its_description_out_of_its_label() {
        let screen =
            "│ ¿Qué total?  │\n│ 1. Con comisión │\n│   Suma lo del banco │\n│ › 2. Sin comisión │";
        let asked = question(screen).unwrap();
        assert_eq!(asked.text, "¿Qué total?");
        assert_eq!(labels(&asked), ["Con comisión", "Sin comisión"]);
    }

    #[test]
    fn a_numbered_list_in_an_answer_is_not_a_question() {
        assert_eq!(question("Hice esto:\n1. Cambié el total\n2. Corrí las pruebas"), None);
        assert_eq!(question("❯ 1. Yes"), None, "one row is not a choice");
        assert_eq!(question(""), None);
    }

    #[test]
    fn a_menu_already_answered_above_newer_output_is_not_a_question() {
        let old = "¿Sigo?\n❯ 1. Sí\n  2. No\n";
        assert!(question(old).is_some());
        assert_eq!(question(&format!("{old}{}", "una línea nueva\n".repeat(6))), None);
    }

    #[test]
    fn the_last_menu_on_screen_is_the_one_asked() {
        let screen = "Primera\n❯ 1. Sí\n  2. No\nSegunda\n❯ 1. Rojo\n  2. Azul";
        let asked = question(screen).unwrap();
        assert_eq!((asked.text.as_str(), labels(&asked)), ("Segunda", vec!["Rojo", "Azul"]));
    }
}
