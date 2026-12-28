//! What the wheel and the touchpad do over a terminal, by the GTK widget's rules
//! (`src/terminal/own.rs`, `scroll`): a program that asked for mouse reports gets wheel steps,
//! one per notch, and Shift scrolls the history instead; a full-screen program on the
//! alternate screen with alternate scroll on gets arrow keys; anything else, a shell prompt or
//! Claude Code's normal screen, scrolls the scrollback and sends nothing. A touchpad moves by
//! pixels: the part of a row it has not moved yet is kept for the next event.
//!
//! A wheel notch that moves a view (the scrollback, the chat list) glides there over
//! [`GLIDE`] instead of jumping: [`Glide`] hands out the travel frame by frame.

use alacritty_terminal::term::TermMode;
use hangar_core::terminal::keys::{self, Key, Mods, MouseKind};
use std::time::{Duration, Instant};

/// How long a wheel notch takes to arrive, eased out so it starts fast and settles.
pub const GLIDE: Duration = Duration::from_millis(150);

/// The travel of wheel notches not handed out yet: started at a notch, and started again with
/// what was left plus the new notch at the next one, so quick notches speed up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glide {
    start: Instant,
    distance: f32,
    done: f32,
}

impl Glide {
    /// Adds `amount` of travel at `now` to what `glide` still has to go; a notch the other
    /// way drops what was left.
    pub fn push(glide: &mut Option<Glide>, amount: f32, now: Instant) {
        let left = glide.map_or(0.0, |g| g.distance - g.done);
        let distance = if left * amount < 0.0 { amount } else { left + amount };
        *glide = Some(Glide { start: now, distance, done: 0.0 });
    }

    /// The travel to hand out at `at`, and whether the glide has arrived.
    pub fn step(&mut self, at: Instant) -> (f32, bool) {
        let t = at.saturating_duration_since(self.start).as_secs_f32() / GLIDE.as_secs_f32();
        let t = t.clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - t).powi(3);
        let want = self.distance * eased;
        // A frame stamped before the travel already handed out (the notch's own first frame
        // is handed out ahead) moves nothing rather than back.
        if want.abs() < self.done.abs() {
            return (0.0, t >= 1.0);
        }
        let step = want - self.done;
        self.done = want;
        (step, t >= 1.0)
    }
}

/// Whether a wheel notch in `mode` moves the scrollback, which glides, rather than going to
/// the program as wheel reports or arrow keys, which stay one per notch.
pub fn glides(mode: TermMode, shift: bool) -> bool {
    let reported = mode.intersects(TermMode::MOUSE_MODE) && !shift;
    let arrows = !reported && mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL);
    !reported && !arrows
}

/// Rows a wheel notch scrolls the history, and the rows of touchpad travel worth one wheel step
/// to a program that takes the wheel.
pub const ROWS_PER_STEP: f32 = 3.0;

/// One wheel or touchpad event: rows, up when positive, and whether it came by pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wheel {
    pub rows: f32,
    pub smooth: bool,
    pub shift: bool,
    /// The cell under the pointer, for a wheel report: column and row from zero.
    pub cell: (usize, usize),
}

/// What an event turned into.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scrolled {
    /// Move the view this many rows into the history (up when positive).
    View(i32),
    /// Send these bytes to the program.
    Send(Vec<u8>),
    Nothing,
}

/// The part of a row or of a wheel step not scrolled yet, kept per terminal.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Scroller {
    rest: f32,
}

impl Scroller {
    /// The part of a history row a touchpad has moved but not scrolled yet, up when positive,
    /// for drawing the rows that far; 0 when the wheel goes to the program instead.
    pub fn part(&self, mode: TermMode) -> f32 {
        let reported = mode.intersects(TermMode::MOUSE_MODE);
        let arrows = mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL);
        if reported || arrows { 0.0 } else { self.rest }
    }

    /// Forgets the part of a row, when typing brings the view back to the live screen.
    pub fn reset(&mut self) {
        self.rest = 0.0;
    }

    pub fn scroll(&mut self, wheel: Wheel, mode: TermMode) -> Scrolled {
        let reported = mode.intersects(TermMode::MOUSE_MODE) && !wheel.shift;
        let arrows = !reported && mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL);
        // A program that takes the wheel gets one step per notch, and a step per three rows of
        // touchpad travel; more would be read as a faster wheel. Part of a notch, which is how
        // Windows reports a precision touchpad, adds up to a step like touchpad travel.
        let amount = if reported { wheel.rows / ROWS_PER_STEP } else { wheel.rows };
        // A change of direction starts over rather than paying back the other way's rest.
        let total = if self.rest * amount < 0.0 { amount } else { self.rest + amount };
        // A glide hands a notch out in float steps; their sum lands a hair short of a row.
        let total = if (total - total.round()).abs() < 1e-3 { total.round() } else { total };
        let whole = total.trunc();
        self.rest = total - whole;
        if whole == 0.0 {
            return Scrolled::Nothing;
        }
        let (up, count) = (whole > 0.0, whole.abs() as usize);
        if reported {
            let button = if up { 64 } else { 65 };
            let sgr = mode.contains(TermMode::SGR_MOUSE);
            let (col, row) = wheel.cell;
            return match keys::mouse(MouseKind::Press, button, Mods::default(), col, row, sgr) {
                Some(bytes) => Scrolled::Send(bytes.repeat(count)),
                None => Scrolled::Nothing,
            };
        }
        if arrows {
            let key = if up { Key::Up } else { Key::Down };
            let app = mode.contains(TermMode::APP_CURSOR);
            return match keys::encode(key, Mods::default(), app) {
                Some(bytes) => Scrolled::Send(bytes.repeat(count)),
                None => Scrolled::Nothing,
            };
        }
        Scrolled::View(whole as i32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touchpad(rows: f32) -> Wheel {
        Wheel { rows, smooth: true, shift: false, cell: (4, 2) }
    }

    fn notch(rows: f32) -> Wheel {
        Wheel { rows, smooth: false, shift: false, cell: (4, 2) }
    }

    #[test]
    fn at_a_shell_prompt_a_touchpad_scrolls_the_view_and_sends_nothing() {
        let mut s = Scroller::default();
        // A fresh terminal has alternate scroll on but is not on the alternate screen.
        let prompt = TermMode::default();
        assert!(prompt.contains(TermMode::ALTERNATE_SCROLL));
        assert_eq!(s.scroll(touchpad(2.0), prompt), Scrolled::View(2));
        assert_eq!(s.scroll(notch(-3.0), prompt), Scrolled::View(-3));
    }

    #[test]
    fn a_touchpad_that_reports_lines_sends_a_program_one_step_per_notch_of_travel() {
        // Windows hands a precision touchpad's travel over as tenths of a notch.
        let mut s = Scroller::default();
        let program = TermMode::MOUSE_REPORT_CLICK | TermMode::SGR_MOUSE;
        let tenth = notch(0.1 * ROWS_PER_STEP);
        let sent: usize =
            (0..10).filter(|_| matches!(s.scroll(tenth, program), Scrolled::Send(_))).count();
        assert_eq!(sent, 1, "ten tenths of a notch are one wheel step, not ten");
        assert!(matches!(s.scroll(notch(ROWS_PER_STEP), program), Scrolled::Send(_)));
    }

    #[test]
    fn fractional_touchpad_travel_adds_up_and_a_turn_starts_over() {
        let mut s = Scroller::default();
        let mode = TermMode::default();
        assert_eq!(s.scroll(touchpad(0.4), mode), Scrolled::Nothing);
        assert_eq!(s.scroll(touchpad(0.4), mode), Scrolled::Nothing);
        assert_eq!(s.scroll(touchpad(0.4), mode), Scrolled::View(1));
        assert_eq!(s.scroll(touchpad(-0.5), mode), Scrolled::Nothing, "the rest up is dropped");
        assert_eq!(s.scroll(touchpad(-0.6), mode), Scrolled::View(-1));
    }

    #[test]
    fn the_part_of_a_row_a_touchpad_moved_is_drawn_only_when_the_view_scrolls() {
        let mut s = Scroller::default();
        let prompt = TermMode::default();
        assert_eq!(s.scroll(touchpad(1.25), prompt), Scrolled::View(1));
        assert_eq!(s.part(prompt), 0.25);
        let program = TermMode::MOUSE_REPORT_CLICK | TermMode::SGR_MOUSE;
        assert_eq!(s.part(program), 0.0, "a program that takes the wheel draws whole rows");
        s.reset();
        assert_eq!(s.part(prompt), 0.0);
    }

    #[test]
    fn a_full_screen_program_with_alternate_scroll_gets_arrows() {
        let mut s = Scroller::default();
        let mode = TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL;
        assert_eq!(s.scroll(notch(2.0), mode), Scrolled::Send(b"\x1b[A\x1b[A".to_vec()));
        let app = mode | TermMode::APP_CURSOR;
        assert_eq!(s.scroll(touchpad(-1.0), app), Scrolled::Send(b"\x1bOB".to_vec()));
        let without = TermMode::ALT_SCREEN;
        assert_eq!(s.scroll(notch(1.0), without), Scrolled::View(1), "no alternate scroll");
    }

    #[test]
    fn a_program_with_mouse_reporting_gets_one_wheel_step_per_notch() {
        let mut s = Scroller::default();
        let mode = TermMode::MOUSE_REPORT_CLICK | TermMode::SGR_MOUSE | TermMode::ALT_SCREEN;
        assert_eq!(s.scroll(notch(3.0), mode), Scrolled::Send(b"\x1b[<64;5;3M".to_vec()));
        assert_eq!(s.scroll(notch(-3.0), mode), Scrolled::Send(b"\x1b[<65;5;3M".to_vec()));
        assert_eq!(s.scroll(touchpad(1.0), mode), Scrolled::Nothing, "a third of a step");
        assert_eq!(s.scroll(touchpad(2.0), mode), Scrolled::Send(b"\x1b[<64;5;3M".to_vec()));
        let shifted = Wheel { shift: true, ..notch(3.0) };
        assert_eq!(s.scroll(shifted, mode), Scrolled::View(3), "Shift scrolls the history");
    }

    #[test]
    fn a_notch_glides_its_whole_travel_eased_out_over_the_glide_time() {
        let start = Instant::now();
        let mut glide = None;
        Glide::push(&mut glide, 3.0, start);
        let mut g = glide.expect("started");
        let (first, done) = g.step(start + GLIDE / 4);
        assert!(!done && first > 0.75 * 3.0 * 0.25, "eased out, fast at first ({first})");
        let (second, done) = g.step(start + GLIDE / 2);
        assert!(!done && second < first, "and slowing ({second})");
        let (rest, done) = g.step(start + GLIDE * 2);
        assert!(done, "it arrives");
        assert!((first + second + rest - 3.0).abs() < 1e-4, "the whole notch, no more");
    }

    #[test]
    fn another_notch_adds_what_was_left_and_one_the_other_way_drops_it() {
        let start = Instant::now();
        let mut glide = None;
        Glide::push(&mut glide, 3.0, start);
        let mut g = glide.expect("started");
        let (moved, _) = g.step(start + GLIDE / 4);
        glide = Some(g);
        Glide::push(&mut glide, 3.0, start + GLIDE / 4);
        let mut g = glide.expect("going on");
        let (rest, done) = g.step(start + GLIDE * 3);
        assert!(done && (moved + rest - 6.0).abs() < 1e-4, "both notches arrive");
        glide = Some(g);
        Glide::push(&mut glide, -3.0, start + GLIDE * 3);
        let (back, _) = glide.expect("turned").step(start + GLIDE * 5);
        assert_eq!(back, -3.0, "a turn starts over");
    }

    #[test]
    fn a_frame_stamped_before_the_travel_handed_out_moves_nothing_back() {
        let start = Instant::now();
        let mut glide = None;
        Glide::push(&mut glide, 3.0, start);
        let mut g = glide.expect("started");
        let (ahead, _) = g.step(start + GLIDE / 4);
        assert_eq!(g.step(start + GLIDE / 8), (0.0, false), "not back");
        let (rest, done) = g.step(start + GLIDE);
        assert!(done && (ahead + rest - 3.0).abs() < 1e-4);
    }

    #[test]
    fn only_notches_that_move_the_scrollback_glide() {
        assert!(glides(TermMode::default(), false), "a shell prompt");
        let program = TermMode::MOUSE_REPORT_CLICK | TermMode::SGR_MOUSE;
        assert!(!glides(program, false), "a program that takes the wheel gets its steps");
        assert!(glides(program, true), "Shift scrolls the history there");
        let pager = TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL;
        assert!(!glides(pager, false) && !glides(pager, true), "arrows, one per notch");
    }
}
