//! Tile elevations of the current map.
//!
//! The symbol grid shows a rope bridge and the yard beside it as the same kind of floor,
//! but the game refuses a step between two different elevations. The path search then
//! led to a door four tiles away that is nineteen tiles by the ladders, bumped into the
//! edge ten times and toured the town. The state carries the elevation of every tile;
//! this keeps the last grid seen, for the path search to ask.

use serde_json::Value;
use std::cell::RefCell;
use std::rc::Rc;

/// Row-major elevations, 0 to 15.
#[derive(Debug, PartialEq, Eq)]
pub struct Grid {
    map_key: String,
    width: i32,
    height: i32,
    tiles: Vec<u8>,
}

impl Grid {
    pub fn at(&self, x: i32, y: i32) -> u8 {
        if (0..self.width).contains(&x) && (0..self.height).contains(&y) {
            self.tiles[(y * self.width + x) as usize]
        } else {
            0
        }
    }

    fn from_raw(map_key: &str, raw: &Value) -> Option<Self> {
        let rows = raw.as_array().filter(|r| !r.is_empty())?;
        let width = rows[0].as_array()?.len();
        let mut tiles = Vec::with_capacity(width * rows.len());
        for row in rows {
            let row = row.as_array().filter(|r| r.len() == width)?;
            for tile in row {
                tiles.push(tile.get(3)?.as_u64()? as u8);
            }
        }
        // One level everywhere needs no rule.
        let first = tiles.iter().find(|e| !matches!(e, 0 | 15))?;
        if tiles.iter().all(|e| e == first || matches!(e, 0 | 15)) {
            return None;
        }
        Some(Self {
            map_key: map_key.to_string(),
            width: width as i32,
            height: rows.len() as i32,
            tiles,
        })
    }
}

thread_local! {
    static CURRENT: RefCell<(String, Option<Rc<Grid>>)> = const { RefCell::new((String::new(), None)) };
    /// Map and elevation the player last had. On a crossing (15) the tile does not say
    /// whether the player is on the bridge or below it.
    static WALKER: RefCell<(String, u8)> = const { RefCell::new((String::new(), 0)) };
}

/// Notes where the player stands. Called for every look at the field.
pub fn note_walker(map_key: &str, x: i32, y: i32) {
    let tile = CURRENT.with(|c| {
        let c = c.borrow();
        c.1.as_ref().filter(|g| g.map_key == map_key).map(|g| g.at(x, y))
    });
    WALKER.with(|w| {
        let mut w = w.borrow_mut();
        let before = if w.0 == map_key { w.1 } else { 0 };
        let level = tile.map_or(0, |t| after_step(before, t));
        if w.0 != map_key || w.1 != level {
            *w = (map_key.to_string(), level);
        }
    });
}

/// Elevation of the player, who stands on a tile of elevation `tile`.
pub fn walker_level(map_key: &str, tile: u8) -> u8 {
    let before = WALKER.with(|w| {
        let w = w.borrow();
        if w.0 == map_key {
            w.1
        } else {
            0
        }
    });
    after_step(before, tile)
}

/// Takes the elevations of `map_key` from a state. Called for every new map.
pub fn refresh(state: &Value, map_key: &str) {
    CURRENT.with(|c| {
        if c.borrow().0 == map_key {
            return;
        }
        let Some(raw) = state.pointer("/map/porymap/raw_tiles").filter(|r| r.is_array()) else {
            return; // Not in this state; ask again with the next one.
        };
        let grid = Grid::from_raw(map_key, raw).map(Rc::new);
        *c.borrow_mut() = (map_key.to_string(), grid);
    });
}

/// The grid of this map, if it has several levels and the same size as the pilot's map.
pub fn current_for(map_key: &str, width: i32, height: i32) -> Option<Rc<Grid>> {
    CURRENT.with(|c| {
        c.borrow()
            .1
            .clone()
            .filter(|g| g.map_key == map_key && (g.width, g.height) == (width, height))
    })
}

/// Would the game refuse the step? 0 joins everything, 15 is passed under or over.
pub fn refuses(walker: u8, tile: u8) -> bool {
    walker != 0 && tile != 0 && tile != 15 && tile != walker
}

/// Elevation of the walker once it stands on the tile.
pub fn after_step(walker: u8, tile: u8) -> u8 {
    if tile == 15 {
        walker
    } else {
        tile
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn state(rows: &[&[u8]]) -> Value {
        let raw: Vec<Vec<Vec<u8>>> = rows
            .iter()
            .map(|r| r.iter().map(|e| vec![1, 0, 0, *e]).collect())
            .collect();
        json!({"map": {"porymap": {"raw_tiles": raw}}})
    }

    #[test]
    fn keeps_the_grid_of_a_map_with_several_levels() {
        refresh(&state(&[&[3, 3, 4], &[3, 0, 4]]), "TOWN");
        let g = current_for("TOWN", 3, 2).expect("two levels");
        assert_eq!((g.at(2, 0), g.at(1, 1), g.at(9, 9)), (4, 0, 0));
        assert!(current_for("TOWN", 2, 2).is_none(), "another size");
        assert!(current_for("ROUTE", 3, 2).is_none(), "another map");
        // A map on one level has no rule, and replaces the old grid.
        refresh(&state(&[&[3, 3, 15], &[3, 0, 3]]), "HOUSE");
        assert!(current_for("HOUSE", 3, 2).is_none());
        assert!(current_for("TOWN", 3, 2).is_none());
        // A state without tiles changes nothing.
        refresh(&json!({}), "CAVE");
        refresh(&state(&[&[3, 4]]), "CAVE");
        assert!(current_for("CAVE", 2, 1).is_some());
    }

    #[test]
    fn remembers_the_level_on_a_crossing() {
        refresh(&state(&[&[4, 15, 3]]), "PIER");
        note_walker("PIER", 0, 0);
        assert_eq!(walker_level("PIER", 4), 4);
        note_walker("PIER", 1, 0);
        assert_eq!(walker_level("PIER", 15), 4, "still on the bridge");
        assert_eq!(walker_level("DOCK", 15), 0, "nothing known elsewhere");
        note_walker("PIER", 2, 0);
        assert_eq!(walker_level("PIER", 3), 3);
        note_walker("PIER", 1, 0);
        assert_eq!(walker_level("PIER", 15), 3, "below it");
    }

    #[test]
    fn follows_the_rules_of_the_game() {
        assert!(refuses(4, 3) && refuses(3, 4));
        assert!(!refuses(4, 4) && !refuses(4, 0) && !refuses(0, 3) && !refuses(4, 15));
        assert_eq!(after_step(4, 15), 4);
        assert_eq!(after_step(4, 0), 0);
        assert_eq!(after_step(0, 3), 3);
    }
}
