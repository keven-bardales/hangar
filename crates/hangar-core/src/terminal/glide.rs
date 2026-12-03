//! Scrolling of a program that takes the wheel, such as Claude Code's full screen.
//!
//! The program moves whole rows, several per wheel step, and more the closer the steps come. So
//! the steps are paced by the rows it really moved, and the rows glide to where it put them.

/// Steps closer than this make Claude Code move more rows per step.
const CALM_GAP_MS: f64 = 90.0;
/// The most rows still to move, so a program that does not move is not flooded.
const MOST_OWED: f64 = 40.0;
/// A swipe moves something before it covers a whole row.
const HEAD_START: f64 = 0.5;
/// How long a glide takes to cover about two thirds of its way.
const GLIDE_MS: f64 = 60.0;
/// Rows that must agree before a change is taken for a scroll.
const ENOUGH_ROWS: usize = 3;

/// The rows a touchpad has asked for and the program has not moved. Positive is down.
#[derive(Clone, Copy, Debug, Default)]
pub struct Chase {
    owed: f64,
    direction: f64,
    sent_ms: Option<f64>,
}

impl Chase {
    pub fn push(&mut self, rows: f64) {
        if rows == 0.0 {
            return;
        }
        if rows.signum() != self.direction {
            self.direction = rows.signum();
            self.owed = self.direction * HEAD_START;
        }
        self.owed = (self.owed + rows).clamp(-MOST_OWED, MOST_OWED);
    }

    pub fn moved(&mut self, rows: f64) {
        if self.direction != 0.0 {
            self.owed = (self.owed - rows).clamp(-MOST_OWED, MOST_OWED);
        }
    }

    /// The finger lifted: what it asked for and did not get is dropped.
    pub fn stop(&mut self) {
        self.owed = 0.0;
        self.direction = 0.0;
    }

    /// Whether rows are still to be moved, now or after the gap.
    pub fn active(&self) -> bool {
        self.owed * self.direction >= 1.0
    }

    /// Whether a wheel step is sent now, and whether it is up.
    pub fn step(&mut self, now_ms: f64) -> Option<bool> {
        let gap = match self.owed.abs() {
            owed if owed >= 15.0 => CALM_GAP_MS / 3.0,
            owed if owed >= 6.0 => CALM_GAP_MS / 2.0,
            _ => CALM_GAP_MS,
        };
        if !self.active() || self.sent_ms.is_some_and(|sent| now_ms - sent < gap) {
            return None;
        }
        self.sent_ms = Some(now_ms);
        Some(self.direction < 0.0)
    }
}

/// How much of a distance is left after `ms` of gliding.
pub fn left_after(ms: f64) -> f64 {
    (-ms.max(0.0) / GLIDE_MS).exp()
}

/// Rows `from..to` hold what they held before, `by` rows lower (negative: higher).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shift {
    pub by: i32,
    pub from: usize,
    pub to: usize,
}

/// The scroll that turns one screen into the other. A blank row is `None`.
pub fn find_shift(old: &[Option<u64>], new: &[Option<u64>]) -> Option<Shift> {
    if old.len() != new.len() {
        return None;
    }
    let total = old.len() as i32;
    let came = |row: i32, by: i32| {
        usize::try_from(row - by).ok().and_then(|at| old.get(at)) == Some(&new[row as usize])
    };
    let moved = |row: i32, by: i32| {
        let now = new[row as usize];
        now.is_some() && now != old[row as usize] && came(row, by)
    };
    let mut best: Option<(usize, i32)> = None;
    for size in 1..total {
        for by in [size, -size] {
            let count = (0..total).filter(|&row| moved(row, by)).count();
            if count >= ENOUGH_ROWS && best.is_none_or(|(most, _)| count > most) {
                best = Some((count, by));
            }
        }
    }
    let (_, by) = best?;
    let mut first = (0..total).find(|&row| moved(row, by))?;
    let mut last = (0..total).rev().find(|&row| moved(row, by))?;
    // Rows at the edges that look the same where they were and where they are moved too.
    while first > 0 && new[first as usize - 1].is_none() && came(first - 1, by) {
        first -= 1;
    }
    while last + 1 < total && new[last as usize + 1].is_none() && came(last + 1, by) {
        last += 1;
    }
    let from = first.min(first - by).max(0) as usize;
    let to = (last.max(last - by) + 1).min(total) as usize;
    Some(Shift { by, from, to })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(text: &str) -> Vec<Option<u64>> {
        text.chars().map(|c| (c != ' ').then_some(c as u64)).collect()
    }

    #[test]
    fn a_scroll_is_found_between_rows_that_stay() {
        let found = find_shift(&screen("Habcdefg-P"), &screen("Hyzabcde-P"));
        assert_eq!(found, Some(Shift { by: 2, from: 1, to: 8 }));
        let found = find_shift(&screen("Habcdefg-P"), &screen("Hcdefgxy-P"));
        assert_eq!(found, Some(Shift { by: -2, from: 1, to: 8 }));
    }

    #[test]
    fn typing_and_a_new_screen_are_not_a_scroll() {
        assert_eq!(find_shift(&screen("abcdef-P"), &screen("abcdef-Q")), None);
        assert_eq!(find_shift(&screen("abcdefgh"), &screen("stuvwxyz")), None);
        assert_eq!(find_shift(&screen("abcd"), &screen("abcdef")), None);
        assert_eq!(find_shift(&screen("ab      "), &screen("      ab")), None);
    }

    #[test]
    fn a_short_swipe_sends_a_step_and_waits_for_what_it_moved() {
        let mut chase = Chase::default();
        chase.push(0.25);
        assert_eq!(chase.step(0.0), None);
        chase.push(0.25);
        assert_eq!(chase.step(10.0), Some(false));
        chase.moved(3.0);
        chase.push(1.0);
        assert_eq!(chase.step(200.0), None, "the program is ahead of the finger");
        chase.push(2.0);
        assert_eq!(chase.step(210.0), Some(false));
    }

    #[test]
    fn steps_keep_apart_unless_the_finger_is_far_ahead() {
        let mut chase = Chase::default();
        chase.push(-2.0);
        assert_eq!(chase.step(0.0), Some(true));
        assert_eq!(chase.step(40.0), None);
        chase.push(-20.0);
        assert_eq!(chase.step(40.0), Some(true));
    }

    #[test]
    fn turning_around_and_lifting_drop_what_was_owed() {
        let mut chase = Chase::default();
        chase.push(30.0);
        chase.push(-1.0);
        assert_eq!(chase.step(0.0), Some(true));
        chase.push(-9.0);
        chase.stop();
        assert!(!chase.active());
        assert_eq!(chase.step(500.0), None);
    }
}
