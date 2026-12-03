//! The terminal's keyboard extras: Ctrl+Up and Ctrl+Down jump between the shell's prompts
//! (OSC 133) or, in Claude Code, between the person's messages; the link picker labels every
//! link on screen with letters, opens the one typed and copies it when typed with Shift.

use alacritty_terminal::term::TermMode;
use iced::Task;

use super::links::Target;
use crate::app::{App, Message};
use crate::keymap::{KeyName, Stroke};
use crate::screen::Segment;

/// The letters labels are made of, the home row first.
const LABEL_KEYS: &[char] = &['a', 's', 'd', 'f', 'g', 'h', 'j', 'k', 'l'];

/// The link picker over one terminal.
#[derive(Clone, Debug, PartialEq)]
pub struct Picker {
    pub session: String,
    /// Each link on screen: its label, what it opens and the cells it covers.
    pub links: Vec<(String, Target, Vec<Segment>)>,
    /// The letters typed so far.
    pub typed: String,
}

/// `count` labels: one letter each while they fit, else two.
pub fn labels(count: usize) -> Vec<String> {
    let n = LABEL_KEYS.len();
    if count <= n {
        return LABEL_KEYS.iter().take(count).map(char::to_string).collect();
    }
    let pairs = LABEL_KEYS.iter().flat_map(|a| LABEL_KEYS.iter().map(move |b| format!("{a}{b}")));
    pairs.take(count.min(n * n)).collect()
}

/// The line a jump lands on: the nearest target above the view's top row going up, the
/// nearest below it going down, `None` when there is none that way.
pub fn jump(targets: &[i32], top: i32, up: bool) -> Option<i32> {
    if up {
        targets.iter().copied().filter(|l| *l < top).max()
    } else {
        targets.iter().copied().filter(|l| *l > top).min()
    }
}

impl App {
    /// Keys the terminal's extras take before the keymap: the open picker's letters, Ctrl+Up
    /// and Ctrl+Down on the primary screen, and Ctrl+Shift+J. `None` lets the key go on.
    pub(crate) fn term_key(&mut self, stroke: Stroke, text: Option<&str>) -> Option<Task<Message>> {
        if self.term.picker.is_some() {
            return Some(self.picker_key(stroke, text));
        }
        if !self.terminal_keys() {
            return None;
        }
        let id = self.typing_target()?;
        let plain_ctrl = stroke.ctrl && !stroke.alt && !stroke.shift;
        match stroke.key {
            KeyName::Up | KeyName::Down if plain_ctrl => {
                let attached = self.attached.get(&id)?;
                // On the alternate screen the keys belong to the program.
                if attached.screen.mode().contains(TermMode::ALT_SCREEN) {
                    return None;
                }
                let prompts = attached.screen.prompts();
                let targets = if prompts.is_empty() { attached.screen.turns() } else { prompts };
                let top = -(attached.screen.display_offset() as i32);
                match jump(&targets, top, stroke.key == KeyName::Up) {
                    Some(line) => attached.screen.show_at_top(line),
                    None if stroke.key == KeyName::Down => attached.screen.scroll_to_bottom(),
                    None => {}
                }
                self.refresh();
                Some(Task::none())
            }
            KeyName::Char('j') if stroke.ctrl && stroke.shift && !stroke.alt => {
                Some(self.picker_open())
            }
            _ => None,
        }
    }

    /// Labels every link on the screen of the terminal with the keyboard.
    pub(crate) fn picker_open(&mut self) -> Task<Message> {
        let Some(id) = self.typing_target().filter(|id| !self.chat_on(id)) else {
            return Task::none();
        };
        let Some(attached) = self.attached.get(&id) else { return Task::none() };
        let rows: Vec<Vec<char>> =
            attached.view.rows.iter().map(|r| r.iter().map(|g| g.c).collect()).collect();
        let mut found: Vec<(Target, Vec<Segment>)> = Vec::new();
        for (line, row) in rows.iter().enumerate() {
            let mut col = 0;
            while col < row.len() {
                if row[col] == ' ' {
                    col += 1;
                    continue;
                }
                let (mut link, unchecked) = self.link_at(&id, line, col);
                if link.is_none() && !unchecked.is_empty() {
                    // A path never hovered is looked up now: the picker waits on the disk once.
                    self.exists.learn(super::check(unchecked));
                    link = self.link_at(&id, line, col).0;
                }
                let end = link
                    .as_ref()
                    .and_then(|(_, segs)| segs.iter().find(|s| s.line == line).map(|s| s.end));
                match link {
                    Some((target, segs)) => {
                        if !found.iter().any(|(t, s)| *t == target && *s == segs) {
                            found.push((target, segs));
                        }
                        col = end.unwrap_or(col + 1).max(col + 1);
                    }
                    None => {
                        while col < row.len() && row[col] != ' ' {
                            col += 1;
                        }
                    }
                }
            }
        }
        if found.is_empty() {
            self.set_notice("No hay enlaces en pantalla");
            return Task::none();
        }
        let names = labels(found.len());
        let links = names.into_iter().zip(found).map(|(l, (t, s))| (l, t, s)).collect();
        self.term.picker = Some(Picker { session: id, links, typed: String::new() });
        Task::none()
    }

    fn picker_key(&mut self, stroke: Stroke, text: Option<&str>) -> Task<Message> {
        let Some(picker) = self.term.picker.as_mut() else { return Task::none() };
        let KeyName::Char(c) = stroke.key else {
            // Esc, or anything that is not a letter, closes it.
            self.term.picker = None;
            return Task::none();
        };
        let copy = stroke.shift || text.is_some_and(|t| t.chars().any(char::is_uppercase));
        picker.typed.push(c.to_ascii_lowercase());
        let typed = picker.typed.clone();
        let chosen = picker.links.iter().find(|(l, ..)| *l == typed).map(|(_, t, _)| t.clone());
        if let Some(target) = chosen {
            let session = picker.session.clone();
            self.term.picker = None;
            if copy {
                let text = match target {
                    Target::Web(url) | Target::Refused(url) => url,
                    Target::File { path, .. } => path.display().to_string(),
                };
                return self.update(Message::CopyLink(text));
            }
            return self.open_term_link(target, Some(&session), false);
        }
        if !picker.links.iter().any(|(l, ..)| l.starts_with(&typed)) {
            picker.typed.clear();
        }
        Task::none()
    }

    /// The labels to draw over a terminal: those still matching what was typed.
    pub(crate) fn picker_labels(&self, id: &str) -> Vec<(Segment, String)> {
        let Some(picker) = self.term.picker.as_ref().filter(|p| p.session == id) else {
            return Vec::new();
        };
        let matching = picker.links.iter().filter(|(l, ..)| l.starts_with(&picker.typed));
        matching.filter_map(|(l, _, segs)| Some((*segs.first()?, l.clone()))).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_are_one_letter_while_they_fit_and_two_after() {
        assert_eq!(labels(3), ["a", "s", "d"]);
        let many = labels(12);
        assert_eq!(many.len(), 12);
        assert_eq!(&many[..2], ["aa", "as"]);
        assert_eq!(labels(500).len(), 81, "never more than two letters make");
    }

    #[test]
    fn a_jump_goes_to_the_nearest_mark_that_way() {
        let marks = [-40, -12, 3, 9];
        assert_eq!(jump(&marks, 0, true), Some(-12));
        assert_eq!(jump(&marks, -12, true), Some(-40));
        assert_eq!(jump(&marks, -40, true), None);
        assert_eq!(jump(&marks, -40, false), Some(-12));
        assert_eq!(jump(&marks, 9, false), None);
    }
}
