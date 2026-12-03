//! Which turns of a long conversation become widgets: only those near the viewport.
//!
//! The list scrolls anchored to its bottom, so offsets here count from the end of the
//! conversation up, which is how iced reports a bottom-anchored scrollable: 0 is the end,
//! where new turns arrive. A turn far from the viewport is drawn as empty space of its last
//! measured height (or an estimate before it was ever drawn), the way Zed's list and Devin's
//! renderer keep the scroll height without laying the text out.

/// One row of the drawn list, oldest first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Row {
    /// A turn left undrawn, as this much space.
    Gap(f32),
    /// The turn at this index, drawn.
    Turn(usize),
}

/// The rows to draw for turns of these heights (oldest first) with the viewport `viewport`
/// tall at `offset` from the bottom, drawing `margin` more above and below: one row per turn,
/// so the row at a place is always the same turn and keeps its widgets' state while others
/// come and go (merged gaps shifted every row, and each took its neighbour's state).
pub fn rows(heights: &[f32], offset: f32, viewport: f32, margin: f32) -> Vec<Row> {
    let low = offset - margin;
    let high = offset + viewport + margin;
    let mut bottom: f32 = heights.iter().sum();
    let mut rows = Vec::with_capacity(heights.len());
    for (index, height) in heights.iter().enumerate() {
        bottom -= height;
        let top = bottom + height;
        rows.push(if top >= low && bottom <= high { Row::Turn(index) } else { Row::Gap(*height) });
    }
    rows
}

/// The offset from the bottom that puts the top of the turn at `index` at the top of the
/// viewport, or as close as the end allows.
pub fn offset_to_show(heights: &[f32], index: usize, viewport: f32) -> f32 {
    let below: f32 = heights.iter().skip(index + 1).sum();
    let height = heights.get(index).copied().unwrap_or(0.0);
    (below + height - viewport).max(0.0)
}

/// The oldest turn whose top edge is inside the viewport or above it while its bottom shows:
/// the one a reader is looking at.
pub fn top_visible(heights: &[f32], offset: f32, viewport: f32) -> Option<usize> {
    let high = offset + viewport;
    let mut bottom: f32 = heights.iter().sum();
    for (index, height) in heights.iter().enumerate() {
        bottom -= height;
        if bottom < high && bottom + height > offset {
            return Some(index);
        }
    }
    None
}

/// Whether the viewport is near the oldest loaded turn, which is when older turns are paged in.
pub fn near_top(content: f32, offset: f32, viewport: f32, within: f32) -> bool {
    content > 0.0 && offset + viewport >= content - within
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_turns_near_the_viewport_are_drawn() {
        let heights = [100.0; 10];
        let drawn = |rows: Vec<Row>| -> Vec<usize> {
            rows.iter()
                .filter_map(|r| match r {
                    Row::Turn(i) => Some(*i),
                    Row::Gap(_) => None,
                })
                .collect()
        };
        // At the end, a 250 px viewport shows the last three turns.
        assert_eq!(drawn(rows(&heights, 0.0, 250.0, 0.0)), [7, 8, 9]);
        // Scrolled 450 px up, the window moves and the end becomes space too.
        assert_eq!(drawn(rows(&heights, 450.0, 200.0, 0.0)), [3, 4, 5]);
        assert_eq!(drawn(rows(&heights, 450.0, 200.0, 100.0)), [2, 3, 4, 5, 6]);
    }

    #[test]
    fn each_turn_keeps_its_row_wherever_the_list_is_scrolled() {
        let heights = [100.0; 10];
        for offset in [0.0, 120.0, 450.0, 800.0] {
            let rows = rows(&heights, offset, 200.0, 50.0);
            assert_eq!(rows.len(), heights.len(), "one row per turn at {offset}");
            for (at, row) in rows.iter().enumerate() {
                assert!(matches!(row, Row::Turn(i) if *i == at) || *row == Row::Gap(100.0));
            }
        }
    }

    #[test]
    fn the_space_left_keeps_the_total_height() {
        let heights = [30.0, 500.0, 20.0, 80.0, 45.0];
        for offset in [0.0, 60.0, 300.0, 600.0] {
            let total: f32 = rows(&heights, offset, 120.0, 10.0)
                .iter()
                .map(|row| match row {
                    Row::Gap(gap) => *gap,
                    Row::Turn(index) => heights[*index],
                })
                .sum();
            assert_eq!(total, 675.0);
        }
    }

    #[test]
    fn jumping_puts_the_turn_at_the_top() {
        let heights = [100.0, 50.0, 200.0, 100.0];
        assert_eq!(offset_to_show(&heights, 1, 120.0), 230.0);
        assert_eq!(offset_to_show(&heights, 3, 120.0), 0.0);
        assert_eq!(top_visible(&heights, 230.0, 120.0), Some(1));
        assert_eq!(top_visible(&heights, 0.0, 120.0), Some(2));
        assert_eq!(top_visible(&[], 0.0, 120.0), None);
    }

    #[test]
    fn the_top_is_near_when_the_viewport_reaches_it() {
        assert!(near_top(1000.0, 700.0, 250.0, 100.0));
        assert!(!near_top(1000.0, 500.0, 250.0, 100.0));
        assert!(!near_top(0.0, 0.0, 250.0, 100.0));
    }
}
