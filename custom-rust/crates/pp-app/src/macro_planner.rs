//! Tier 3 Full-Game MacroPlanner: clean zero-hardcoding execution of Tier-2 `Raon-1-nano` MacroModes
//! across all Hoenn Stages 00..09 (Gyms 1-8, HM/Key-Item capability epochs, room sweeps, and loop breaking).

use crate::world_nav::{DynamicWorldGraph, ExploreGoal, LiveMapData, ObjInfo};
use std::collections::{HashMap, HashSet};

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MacroMode {
    AdvanceFrontier,
    SweepRoom,
    HealAtCenter,
    ShopAtMart,
    GrindOrDetour,
    ChallengeArena,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlayerCapabilities {
    pub party_size: usize,
    pub party_lv: u32,
    pub badges: u32,
    pub key_item_count: usize,
    pub hm_count: usize,
    pub can_cut: bool,
    pub can_flash: bool,
    pub can_rock_smash: bool,
    pub can_strength: bool,
    pub can_surf: bool,
    pub can_fly: bool,
    pub can_dive: bool,
    pub can_waterfall: bool,
    pub has_devon_scope: bool,
    pub has_bike: bool,
}

impl PlayerCapabilities {
    pub fn cap_signature(&self) -> u64 {
        let mut s = 0u64;
        s |= (self.party_size > 0) as u64;
        s |= (self.badges as u64 & 0xF) << 1;
        s |= ((self.key_item_count as u64) & 0x3F) << 5;
        s |= ((self.hm_count as u64) & 0xF) << 11;
        s |= (self.can_cut as u64) << 15;
        s |= (self.can_flash as u64) << 16;
        s |= (self.can_rock_smash as u64) << 17;
        s |= (self.can_strength as u64) << 18;
        s |= (self.can_surf as u64) << 19;
        s |= (self.can_fly as u64) << 20;
        s |= (self.can_dive as u64) << 21;
        s |= (self.can_waterfall as u64) << 22;
        s |= (self.has_devon_scope as u64) << 23;
        s |= (self.has_bike as u64) << 24;
        s
    }

    pub fn is_hm_obstacle_ready(&self, o: &ObjInfo) -> bool {
        (self.can_cut && o.graphics_id.contains("CUTTABLE_TREE"))
            || (self.can_rock_smash && o.graphics_id.contains("BREAKABLE_ROCK"))
            || (self.can_strength && o.graphics_id.contains("PUSHABLE_BOULDER"))
            || (self.has_devon_scope && o.graphics_id.contains("KECLEON"))
    }

    pub fn usable_hm_mask(&self) -> u8 {
        (self.can_cut as u8)
            | ((self.can_rock_smash as u8) << 1)
            | ((self.can_strength as u8) << 2)
            | ((self.has_devon_scope as u8) << 3)
    }
}

#[derive(Debug, Clone, Default)]
pub struct MacroPlanner {
    pub last_cap_sig: u64,
    pub cap_epoch: usize,
    pub last_usable_hm_mask: u8,
    pub hm_gated_maps: HashMap<String, u8>,
    pub revisit_candidates: HashSet<String>,
}

impl MacroPlanner {
    pub fn new() -> Self {
        Self::default()
    }

    /// Reopen previously HM/Key-Item gated maps ONLY when the matching usable HM capability unlocks.
    pub fn on_capability_change(&mut self, graph: &mut DynamicWorldGraph, caps: &PlayerCapabilities) -> bool {
        let cur_hm = caps.usable_hm_mask();
        let newly_unlocked = cur_hm & !self.last_usable_hm_mask;
        self.last_usable_hm_mask = cur_hm;
        let sig = caps.cap_signature();
        if sig != self.last_cap_sig {
            self.last_cap_sig = sig;
            self.cap_epoch += 1;
            if newly_unlocked != 0 {
                let mut promoted = Vec::new();
                for (m, mask) in &mut self.hm_gated_maps {
                    if (*mask & newly_unlocked) != 0 {
                        promoted.push(m.clone());
                    }
                    *mask &= !cur_hm;
                }
                for m in promoted {
                    self.revisit_candidates.insert(m);
                }
                self.hm_gated_maps.retain(|_, mask| *mask != 0);
            }
            graph.blocked_edges.clear();
            graph.blocked_border_tiles.clear();
            graph.cleared_minor_rooms.clear();
            graph.epoch_visited.clear();
            for sm in &graph.service_maps {
                graph.epoch_visited.insert(sm.clone());
            }
            return true;
        }
        false
    }

    /// Universal room-pending diagnostic fed into `<obs>` v5 (`none` | `obj` | `wall`).
    pub fn room_pending_kind(graph: &DynamicWorldGraph, map: &LiveMapData, caps: &PlayerCapabilities) -> &'static str {
        let has_ready_hm = map.solid_obstacles().iter().any(|o| {
            caps.is_hm_obstacle_ready(o)
                && !graph.interacted_keys.contains(&DynamicWorldGraph::obj_key(&map.map_key, o))
        });
        if has_ready_hm {
            return "obj";
        }
        let has_pending_obj = (map.connections.is_empty() || graph.edges.get(&map.map_key).is_none_or(|e| e.len() <= 1))
            && !map.has_service_counter()
            && map.real_objects().iter().any(|o| {
                !graph.interacted_keys.contains(&DynamicWorldGraph::obj_key(&map.map_key, o))
            });
        if map.connections.is_empty()
            && !map.has_service_counter()
            && !map.is_trainer_arena()
            && !has_pending_obj
            && (map.width * map.height) <= 120
            && !graph.wall_swept_maps.contains(&map.map_key)
        {
            return "wall";
        }
        if has_pending_obj {
            "obj"
        } else {
            "none"
        }
    }

    pub fn is_map_looping(graph: &DynamicWorldGraph) -> bool {
        let n = graph.recent_maps.len();
        n >= 4
            && graph.recent_maps[n - 1] == graph.recent_maps[n - 3]
            && graph.recent_maps[n - 2] == graph.recent_maps[n - 4]
            && graph.recent_maps[n - 1] != graph.recent_maps[n - 2]
    }

    /// Pure continuous-SDS orchestration across all room sweeps, HM obstacles, healing, shopping, arena & frontier progression.
    #[allow(clippy::too_many_arguments)]
    pub fn plan_sds(
        &mut self,
        graph: &mut DynamicWorldGraph,
        map: &LiveMapData,
        caps: &PlayerCapabilities,
        avoid_grass: bool,
        hp_ratio: f32,
        heal_urgency: f32,
        shop_urgency: f32,
        row_boost: [f32; 6],
        recovery_target: Option<&str>,
        macro_target: Option<&str>,
        room_exit_blocked: bool,
    ) -> Option<ExploreGoal> {
        self.revisit_candidates.remove(&map.map_key);
        let mut gate_mask = 0u8;
        for o in map.solid_obstacles() {
            if !caps.is_hm_obstacle_ready(o) {
                gate_mask |= LiveMapData::hm_gate_mask(o);
            }
        }
        if gate_mask != 0 {
            *self.hm_gated_maps.entry(map.map_key.clone()).or_insert(0) |= gate_mask;
        }
        let effective_macro = macro_target.or_else(|| {
            (heal_urgency < 0.50 && !self.revisit_candidates.is_empty())
                .then(|| self.revisit_candidates.iter().next().map(|s| s.as_str()))
                .flatten()
        });
        let allow_wall_sweep = caps.party_size == 0
            || room_exit_blocked
            || Self::room_pending_kind(graph, map, caps) == "wall";
        graph.plan_next_goal_sds(
            map,
            avoid_grass,
            heal_urgency,
            shop_urgency,
            row_boost,
            hp_ratio,
            recovery_target,
            effective_macro,
            room_exit_blocked,
            allow_wall_sweep,
            caps.party_lv,
            Some(caps),
        )
    }

    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub fn plan_for_mode(
        &mut self,
        graph: &mut DynamicWorldGraph,
        map: &LiveMapData,
        mode: MacroMode,
        caps: &PlayerCapabilities,
        avoid_grass: bool,
        recovery_target: Option<&str>,
        room_exit_blocked: bool,
    ) -> Option<ExploreGoal> {
        let (heal_urgency, shop_urgency, hp_ratio) = match mode {
            MacroMode::HealAtCenter => (0.95, 0.0, 0.35),
            MacroMode::ShopAtMart => (0.0, 0.90, 1.0),
            _ => (0.0, 0.0, 1.0),
        };
        let mut boost = [0.0f32; 6];
        if mode == MacroMode::SweepRoom {
            boost[3] = 0.15;
        } else if mode == MacroMode::ChallengeArena {
            boost[2] = 0.15;
        }
        self.plan_sds(
            graph,
            map,
            caps,
            avoid_grass,
            hp_ratio,
            heal_urgency,
            shop_urgency,
            boost,
            recovery_target,
            None,
            room_exit_blocked,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world_nav::WarpInfo;
    use pp_types::Button;

    fn mk_bedroom_2f() -> LiveMapData {
        let rows = [
            "#########",
            "#......S#",
            "#.......#",
            "#..###..#",
            "#.......#",
            "#.......#",
            "#.......#",
            "#########",
        ];
        LiveMapData {
            location: "TEST_BEDROOM_2F".to_string(),
            map_key: "TESTBEDROOM2F".to_string(),
            player: (4, 4),
            grid: rows.iter().map(|r| r.chars().collect()).collect(),
            width: 9,
            height: 8,
            warps: vec![WarpInfo { x: 7, y: 1, dest_map: "TEST_1F".to_string() }],
            objects: vec![],
            connections: vec![],
        }
    }

    #[test]
    fn bedroom_2f_detects_wall_sweep_before_stairs() {
        let mut g = DynamicWorldGraph::new();
        let m = mk_bedroom_2f();
        let caps = PlayerCapabilities::default();
        g.observe_map(&m, 0);
        assert_eq!(MacroPlanner::room_pending_kind(&g, &m, &caps), "wall");
        let mut mp = MacroPlanner::new();
        let goal = mp.plan_for_mode(&mut g, &m, MacroMode::SweepRoom, &caps, true, None, false);
        assert!(matches!(goal, Some(ExploreGoal::Interact { face: Button::Up, .. })));
    }

    #[test]
    fn capability_unlock_reopens_hm_gated_maps() {
        let mut g = DynamicWorldGraph::new();
        let mut mp = MacroPlanner::new();
        let mut caps = PlayerCapabilities { party_size: 1, party_lv: 14, badges: 0, ..Default::default() };
        mp.on_capability_change(&mut g, &caps);
        mp.hm_gated_maps.insert("ROUTE116".to_string(), 1 << 0);
        // Acquiring HM01 without Stone Badge (can_cut=false) must NOT reopen Cut-gated maps
        caps.hm_count = 1;
        assert!(mp.on_capability_change(&mut g, &caps));
        assert!(!mp.revisit_candidates.contains("ROUTE116"));
        // Earning Stone Badge + Cut unlocks ROUTE116
        caps.badges = 1;
        caps.can_cut = true;
        assert!(mp.on_capability_change(&mut g, &caps));
        assert!(mp.revisit_candidates.contains("ROUTE116"));

        // BERRY_TREE produces hm_gate_mask=0 and never polls into hm_gated_maps
        let berry = ObjInfo {
            x: 1,
            y: 1,
            graphics_id: "OBJ_EVENT_GFX_BERRY_TREE".into(),
            movement_type: "MOVEMENT_TYPE_BERRY_TREE_GROWTH".into(),
            trainer_type: "TRAINER_TYPE_NONE".into(),
            range_x: 0,
            range_y: 0,
        };
        assert_eq!(LiveMapData::hm_gate_mask(&berry), 0);
    }

    #[test]
    fn grind_or_detour_does_not_seal_room_edges() {
        let mut g = DynamicWorldGraph::new();
        let m = mk_bedroom_2f();
        let mut m2 = m.clone();
        m2.map_key = "TEST1F".to_string();
        g.observe_map(&m, 0);
        g.observe_map(&m2, 0);
        g.observe_map(&m, 0);
        g.observe_map(&m2, 0);
        g.observe_map(&m, 0);
        assert!(MacroPlanner::is_map_looping(&g));
        let mut mp = MacroPlanner::new();
        let caps = PlayerCapabilities::default();
        let _ = mp.plan_for_mode(&mut g, &m, MacroMode::GrindOrDetour, &caps, true, None, false);
        assert!(g.blocked_edges.is_empty());
    }
}
