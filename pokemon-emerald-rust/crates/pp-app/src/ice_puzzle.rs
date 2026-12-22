//! Sootopolis Gym ice puzzle model.
//!
//! The 1F floor has 64 THIN_ICE tiles (behavior 38).  Stepping on a thin-ice
//! tile increments VAR_ICE_STEP_COUNT and cracks it; stepping on a cracked
//! tile resets the counter to 0 and breaks it -> FallThroughIce -> B1F.
//! The three stair pairs (SLIDE_SOUTH metatile 71 -> 0x207 Stairs) unlock at
//! VAR_ICE_STEP_COUNT 8 / 28 / 67; OnTransition starts the count at 1 and each
//! unlock adds 1, so the ice must be walked exactly once:
//! 7 + 19 + 38 = 64 (a Hamiltonian path over the ice).
//!
//! The builder (`_build_ice_plan`) solves that path and exposes it in the
//! `/mcp/get_map_data` response as `ice_puzzle.plan`; this module just follows
//! it: each plan tile is adjacent to the previous one, so the pilot can issue
//! a WalkTile step and the game advances the ice state.

use serde_json::Value;
use std::collections::HashSet;

pub type Tile = (i32, i32);

#[derive(Debug, Clone, Default)]
pub struct IcePuzzle {
    pub map_key: String,
    /// Thin-ice tiles not stepped on yet.
    pub thin: HashSet<Tile>,
    /// Stepped-on (cracked) tiles.  Stepping on them again resets the count.
    pub cracked: HashSet<Tile>,
    /// (stair tile, unlock threshold)
    pub stairs: Vec<(Tile, u32)>,
    /// Stair tiles whose threshold has been reached (walkable now).
    pub unlocked: HashSet<Tile>,
    pub step_count: u32,
    /// Ordered walk plan: ice tiles (Hamiltonian path) then the unlocked stairs.
    pub plan: Vec<Tile>,
    pub plan_idx: usize,
    pub last_player: Option<Tile>,
    pub solved: bool,
}

fn parse_tiles(v: Option<&Value>) -> Vec<Tile> {
    let mut out = Vec::new();
    if let Some(arr) = v.and_then(|x| x.as_array()) {
        for t in arr {
            let Some(a) = t.as_array() else { continue };
            if a.len() < 2 {
                continue;
            }
            let (Some(x), Some(y)) = (a[0].as_i64(), a[1].as_i64()) else {
                continue;
            };
            out.push((x as i32, y as i32));
        }
    }
    out
}

impl IcePuzzle {
    /// Parse the `ice_puzzle` block of a `/mcp/get_map_data` response.
    pub fn from_map_json(v: &Value, map_key: &str) -> Option<Self> {
        let ip = v.get("ice_puzzle")?;
        if ip.is_null() {
            return None;
        }
        let thin: HashSet<Tile> = parse_tiles(ip.get("thin")).into_iter().collect();
        if thin.is_empty() {
            return None;
        }
        let mut stairs = Vec::new();
        if let Some(arr) = ip.get("stairs").and_then(|x| x.as_array()) {
            for t in arr {
                let Some(a) = t.as_array() else { continue };
                if a.len() < 3 {
                    continue;
                }
                let (Some(x), Some(y), Some(thr)) = (a[0].as_i64(), a[1].as_i64(), a[2].as_i64())
                else {
                    continue;
                };
                stairs.push(((x as i32, y as i32), thr as u32));
            }
        }
        let plan: Vec<Tile> = parse_tiles(ip.get("plan"));
        Some(Self {
            map_key: map_key.to_string(),
            thin,
            cracked: HashSet::new(),
            stairs,
            unlocked: HashSet::new(),
            step_count: 1,
            plan,
            plan_idx: 0,
            last_player: None,
            solved: false,
        })
    }

    /// OnTransition sets VAR_ICE_STEP_COUNT = 1 on every map entry.
    pub fn on_enter(&mut self, player: Tile) {
        self.last_player = Some(player);
        self.step_count = 1;
    }

    /// Called on every observe_map with the player's position (same map).
    pub fn observe(&mut self, player: Tile) {
        if self.last_player == Some(player) {
            return;
        }
        self.last_player = Some(player);
        if self.thin.remove(&player) {
            self.cracked.insert(player);
            self.step_count = self.step_count.saturating_add(1);
            loop {
                let hit = self.stairs.iter().any(|(_, t)| *t == self.step_count);
                if !hit {
                    break;
                }
                let cur = self.step_count;
                for (tile, thr) in &self.stairs {
                    if *thr == cur {
                        self.unlocked.insert(*tile);
                    }
                }
                // OnFrame UnlockXStairs: addvar VAR_ICE_STEP_COUNT, 1
                self.step_count += 1;
            }
        } else if self.cracked.contains(&player) {
            // Cracked ice: VAR_ICE_STEP_COUNT = 0 -> FallThroughIce -> B1F.
            self.step_count = 0;
        }
    }

    /// Next tile to walk to; advances past the player's current tile first.
    pub fn next_target(&mut self, player: Tile) -> Option<Tile> {
        if self.solved {
            return None;
        }
        while self.plan_idx < self.plan.len() && self.plan[self.plan_idx] == player {
            self.plan_idx += 1;
        }
        if self.plan_idx >= self.plan.len() {
            self.solved = true;
            return None;
        }
        Some(self.plan[self.plan_idx])
    }

    /// Read-only peek at the next plan tile (same advancement rule).
    pub fn current_target(&self, player: Tile) -> Option<Tile> {
        if self.solved {
            return None;
        }
        let mut i = self.plan_idx;
        while i < self.plan.len() && self.plan[i] == player {
            i += 1;
        }
        self.plan.get(i).copied()
    }

    /// Make unlocked stair tiles walkable in the runtime grid (they are
    /// SLIDE_SOUTH '↓' until the game's setmetatile turns them into Stairs).
    pub fn apply_to_map(&self, map: &mut crate::world_nav::LiveMapData) {
        for &(x, y) in &self.unlocked {
            if x < 0 || y < 0 {
                continue;
            }
            let (xi, yi) = (x as usize, y as usize);
            if yi < map.grid.len() && xi < map.grid[yi].len() && map.grid[yi][xi] == '↓' {
                map.grid[yi][xi] = '.';
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tiny() -> IcePuzzle {
        IcePuzzle::from_map_json(
            &json!({
                "ice_puzzle": {
                    "thin": [[1, 1], [2, 1], [3, 1]],
                    "stairs": [[4, 1, 4]],
                    "plan": [[1, 1], [2, 1], [3, 1], [4, 1]]
                }
            }),
            "TEST",
        )
        .expect("parsed")
    }

    #[test]
    fn from_map_json_parses_and_rejects_empty() {
        let p = tiny();
        assert_eq!(p.thin.len(), 3);
        assert_eq!(p.stairs, vec![((4, 1), 4)]);
        assert_eq!(p.plan.len(), 4);
        assert!(IcePuzzle::from_map_json(&json!({}), "X").is_none());
        assert!(IcePuzzle::from_map_json(
            &json!({"ice_puzzle": {"thin": [], "stairs": [], "plan": []}}),
            "X"
        )
        .is_none());
    }

    #[test]
    fn stepping_thin_ice_counts_and_unlocks_stairs_at_threshold() {
        let mut p = tiny();
        p.on_enter((0, 1));
        assert_eq!(p.step_count, 1);
        p.observe((1, 1));
        assert_eq!(p.step_count, 2);
        assert!(!p.thin.contains(&(1, 1)));
        assert!(p.cracked.contains(&(1, 1)));
        p.observe((2, 1));
        p.observe((3, 1));
        // count reached 4 -> threshold hit -> unlock + addvar 1 -> 5
        assert_eq!(p.step_count, 5);
        assert!(p.unlocked.contains(&(4, 1)));
    }

    #[test]
    fn cracked_ice_resets_the_count() {
        let mut p = tiny();
        p.on_enter((0, 1));
        p.observe((1, 1));
        assert_eq!(p.step_count, 2);
        p.observe((2, 1));
        p.observe((1, 1)); // cracked -> reset
        assert_eq!(p.step_count, 0);
    }

    #[test]
    fn next_target_advances_only_when_player_reaches_the_plan_tile() {
        let mut p = tiny();
        p.on_enter((0, 1));
        assert_eq!(p.next_target((0, 1)), Some((1, 1)));
        assert_eq!(p.next_target((0, 1)), Some((1, 1)));
        assert_eq!(p.next_target((1, 1)), Some((2, 1)));
        assert_eq!(p.next_target((2, 1)), Some((3, 1)));
        assert_eq!(p.next_target((3, 1)), Some((4, 1)));
        assert_eq!(p.next_target((4, 1)), None);
        assert!(p.solved);
    }
}
