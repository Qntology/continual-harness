//! Offscreen bag scrolling: pre-scroll before clicking, Red 1-D list vs Emerald 5 pockets (LEFT/RIGHT + UP/DOWN).

use pp_nms::MIN_VISIBLE_RATIO_FOR_CUTOUT;
use pp_types::{Button, GameTitle};

pub const VISIBLE_ROWS: usize = 5;
pub const SCROLL_REWIND_MS: i64 = 400;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BagPos {
    pub pocket: usize,
    pub row: usize,
}

/// Fraction of a row's height visible in the `VISIBLE_ROWS` window starting at `top_row`.
pub fn row_visible_ratio(row: usize, top_row: usize) -> f32 {
    if row >= top_row && row < top_row + VISIBLE_ROWS {
        1.0
    } else {
        0.0
    }
}

pub fn needs_pre_scroll(visible_ratio: f32) -> bool {
    visible_ratio < MIN_VISIBLE_RATIO_FOR_CUTOUT
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BagNavError {
    PocketOutOfRange,
    RedHasNoPockets,
}

/// Button sequence from the cursor to the target row. Emerald pockets wrap around (shortest direction).
pub fn plan_bag_navigation(
    title: GameTitle,
    from: BagPos,
    to: BagPos,
    pockets: usize,
) -> Result<Vec<Button>, BagNavError> {
    let mut out = vec![];
    match title {
        GameTitle::Red => {
            if to.pocket != 0 || from.pocket != 0 {
                return Err(BagNavError::RedHasNoPockets);
            }
        }
        _ => {
            if from.pocket >= pockets || to.pocket >= pockets {
                return Err(BagNavError::PocketOutOfRange);
            }
            let fwd = (to.pocket + pockets - from.pocket) % pockets;
            let back = (from.pocket + pockets - to.pocket) % pockets;
            if fwd <= back {
                out.extend(std::iter::repeat(Button::Right).take(fwd));
            } else {
                out.extend(std::iter::repeat(Button::Left).take(back));
            }
        }
    }
    // row cursor resets to the top of a pocket after a pocket change
    let start_row = if from.pocket != to.pocket {
        0
    } else {
        from.row
    };
    if to.row >= start_row {
        out.extend(std::iter::repeat(Button::Down).take(to.row - start_row));
    } else {
        out.extend(std::iter::repeat(Button::Up).take(start_row - to.row));
    }
    Ok(out)
}

/// Pre-scroll then select: only the scroll part when the target is not yet visible enough.
pub fn plan_pre_scroll(top_row: usize, target_row: usize) -> Vec<Button> {
    if row_visible_ratio(target_row, top_row) >= MIN_VISIBLE_RATIO_FOR_CUTOUT {
        return vec![];
    }
    if target_row >= top_row + VISIBLE_ROWS {
        std::iter::repeat(Button::Down)
            .take(target_row + 1 - (top_row + VISIBLE_ROWS))
            .collect()
    } else {
        std::iter::repeat(Button::Up)
            .take(top_row - target_row)
            .collect()
    }
}

/// Absorb tiny opposite-direction wobbles that arrive within SCROLL_REWIND_MS of a primary scroll.
pub fn merge_scroll_events(events: &[(i64, i32)]) -> Vec<(i64, i32)> {
    let mut out: Vec<(i64, i32)> = vec![];
    for &(t, d) in events {
        if let Some(&(pt, pd)) = out.last() {
            if pd.signum() == -d.signum() && d.abs() <= 1 && t - pt <= SCROLL_REWIND_MS {
                continue;
            }
        }
        out.push((t, d));
    }
    out
}

/// Chain of B presses that backs out of `depth` nested menus to the overworld.
pub fn exit_to_overworld(depth: usize) -> Vec<Button> {
    vec![Button::B; depth]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visibility_and_pre_scroll() {
        assert!(needs_pre_scroll(0.2) && !needs_pre_scroll(0.35));
        assert_eq!(row_visible_ratio(7, 0), 0.0);
        assert_eq!(plan_pre_scroll(0, 7), vec![Button::Down; 3]);
        assert_eq!(plan_pre_scroll(6, 2), vec![Button::Up; 4]);
        assert!(plan_pre_scroll(0, 3).is_empty());
    }

    #[test]
    fn red_has_no_pocket_switch_emerald_wraps() {
        let r = plan_bag_navigation(
            GameTitle::Red,
            BagPos { pocket: 0, row: 1 },
            BagPos { pocket: 0, row: 4 },
            1,
        )
        .unwrap();
        assert_eq!(r, vec![Button::Down; 3]);
        assert_eq!(
            plan_bag_navigation(
                GameTitle::Red,
                BagPos { pocket: 0, row: 0 },
                BagPos { pocket: 1, row: 0 },
                1
            ),
            Err(BagNavError::RedHasNoPockets)
        );
        let e = plan_bag_navigation(
            GameTitle::Emerald,
            BagPos { pocket: 0, row: 3 },
            BagPos { pocket: 4, row: 2 },
            5,
        )
        .unwrap();
        assert_eq!(
            e,
            vec![Button::Left, Button::Down, Button::Down],
            "0 -> 4 is one LEFT with wrap; row resets to 0"
        );
        let e2 = plan_bag_navigation(
            GameTitle::Emerald,
            BagPos { pocket: 1, row: 0 },
            BagPos { pocket: 3, row: 0 },
            5,
        )
        .unwrap();
        assert_eq!(e2, vec![Button::Right, Button::Right]);
        assert_eq!(
            plan_bag_navigation(
                GameTitle::Emerald,
                BagPos { pocket: 0, row: 0 },
                BagPos { pocket: 9, row: 0 },
                5
            ),
            Err(BagNavError::PocketOutOfRange)
        );
    }

    #[test]
    fn rewind_wobble_merged_and_exit_chain() {
        let ev = [(0, 3), (100, -1), (900, -1), (950, 2)];
        assert_eq!(merge_scroll_events(&ev), vec![(0, 3), (900, -1), (950, 2)]);
        assert_eq!(exit_to_overworld(3), vec![Button::B; 3]);
    }
}
