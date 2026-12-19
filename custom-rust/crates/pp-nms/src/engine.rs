//! PokeNmsBattleEngine: routes each screen to SpatialDedup or TacticalAssign, applies the Format Gate
//! and produces separate [BATTLE] / [MOVE] candidate queues with Top-3 and margins.

use pp_types::{Polarity, Rect, ScreenKind, TieKind};
use pp_vision::UiCandidate;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::HashMap;

pub const DECISIVE_MARGIN: f32 = 0.15;
pub const CONTESTED_MARGIN: f32 = 0.03;
pub const MIN_VISIBLE_RATIO_FOR_CUTOUT: f32 = 0.35;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NmsMode {
    SpatialDedup,
    TacticalAssign,
}

pub fn route(screen: ScreenKind) -> NmsMode {
    if screen.is_spatial() {
        NmsMode::SpatialDedup
    } else {
        NmsMode::TacticalAssign
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Scored {
    pub id: u32,
    pub battle: f32,
    pub mv: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RankedCandidate {
    pub id: u32,
    pub label: String,
    pub rect: Rect,
    pub score: f32,
    pub margin_over_runner_up: f32,
    pub tie: TieKind,
    pub require_pre_scroll: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DualQueues {
    pub mode: NmsMode,
    pub battle: Vec<RankedCandidate>,
    pub mv: Vec<RankedCandidate>,
    pub rejected: Vec<(u32, String)>,
}

impl DualQueues {
    pub fn queue(&self, p: Polarity) -> &[RankedCandidate] {
        match p {
            Polarity::Battle => &self.battle,
            Polarity::Move => &self.mv,
        }
    }
}

pub fn classify_margin(margin: f32) -> TieKind {
    if margin >= DECISIVE_MARGIN {
        TieKind::Decisive
    } else if margin >= CONTESTED_MARGIN {
        TieKind::Contested
    } else {
        TieKind::Tied
    }
}

pub struct PokeNmsBattleEngine;

impl PokeNmsBattleEngine {
    /// Format Gate (tactical) / spatial dedup. Returns survivors and (id, reason) rejects.
    pub fn filter(
        screen: ScreenKind,
        cands: &[UiCandidate],
    ) -> (Vec<UiCandidate>, Vec<(u32, String)>) {
        let mut rejected = vec![];
        let mut alive: Vec<UiCandidate> = vec![];
        for c in cands {
            let bad = if c.pp_zero {
                Some("pp_zero")
            } else if c.fainted {
                Some("fainted")
            } else if c.locked {
                Some("locked")
            } else if c.is_chrome_disabled || !c.is_active {
                Some("chrome")
            } else if !c.rect.is_finite() {
                Some("non_finite_rect")
            } else {
                None
            };
            match bad {
                Some(r) if route(screen) == NmsMode::TacticalAssign => {
                    rejected.push((c.id, r.to_string()))
                }
                _ => alive.push(c.clone()),
            }
        }
        if route(screen) == NmsMode::SpatialDedup {
            // box NMS on overlapping tiles: keep the higher hint
            alive.sort_by(|a, b| {
                b.score_hint
                    .partial_cmp(&a.score_hint)
                    .unwrap_or(Ordering::Equal)
                    .then(a.id.cmp(&b.id))
            });
            let mut kept: Vec<UiCandidate> = vec![];
            for c in alive {
                if let Some(k) = kept
                    .iter()
                    .find(|k| k.rect.iou(&c.rect) >= 0.5 && k.label == c.label)
                {
                    rejected.push((c.id, format!("duplicate_of_{}", k.id)));
                } else {
                    kept.push(c);
                }
            }
            alive = kept;
            alive.sort_by_key(|c| c.id);
        }
        (alive, rejected)
    }

    fn rank(
        survivors: &[UiCandidate],
        scores: &HashMap<u32, f32>,
        top: usize,
    ) -> Vec<RankedCandidate> {
        let mut v: Vec<(&UiCandidate, f32)> = survivors
            .iter()
            .filter_map(|c| scores.get(&c.id).filter(|s| s.is_finite()).map(|s| (c, *s)))
            .collect();
        v.sort_by(|a, b| {
            b.1.partial_cmp(&a.1)
                .unwrap_or(Ordering::Equal)
                .then(a.0.id.cmp(&b.0.id))
        });
        let runner = |i: usize| v.get(i + 1).map(|x| x.1);
        v.iter()
            .enumerate()
            .take(top)
            .map(|(i, (c, s))| {
                let margin = runner(i).map_or(*s, |r| s - r);
                RankedCandidate {
                    id: c.id,
                    label: c.label.clone(),
                    rect: c.rect,
                    score: *s,
                    margin_over_runner_up: margin,
                    tie: classify_margin(margin),
                    require_pre_scroll: c.visible_ratio < MIN_VISIBLE_RATIO_FOR_CUTOUT,
                }
            })
            .collect()
    }

    pub fn build_queues(
        screen: ScreenKind,
        cands: &[UiCandidate],
        scores: &[Scored],
    ) -> DualQueues {
        let (survivors, rejected) = Self::filter(screen, cands);
        let b: HashMap<u32, f32> = scores.iter().map(|s| (s.id, s.battle)).collect();
        let m: HashMap<u32, f32> = scores.iter().map(|s| (s.id, s.mv)).collect();
        DualQueues {
            mode: route(screen),
            battle: Self::rank(&survivors, &b, 3),
            mv: Self::rank(&survivors, &m, 3),
            rejected,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cand(id: u32, label: &str, x: f32) -> UiCandidate {
        UiCandidate::simple(id, label, Rect::new(x, 0.5, 0.2, 0.1))
    }

    #[test]
    fn routing_by_screen() {
        assert_eq!(route(ScreenKind::FieldOverworld), NmsMode::SpatialDedup);
        assert_eq!(route(ScreenKind::BattleMoves), NmsMode::TacticalAssign);
        assert_eq!(route(ScreenKind::ShopModal4Depth), NmsMode::TacticalAssign);
    }

    #[test]
    fn tactical_gate_removes_chrome_and_keeps_similar_siblings() {
        let mut a = cand(0, "Thunderbolt", 0.1);
        a.pp_zero = true;
        let b = cand(1, "Thunderbolt-ish", 0.35);
        let mut c = cand(2, "Ice Beam", 0.6);
        c.fainted = false;
        let mut d = cand(3, "Surf", 0.8);
        d.locked = true;
        let scores = vec![
            Scored {
                id: 0,
                battle: 0.99,
                mv: 0.1,
            },
            Scored {
                id: 1,
                battle: 0.8,
                mv: 0.3,
            },
            Scored {
                id: 2,
                battle: 0.5,
                mv: 0.9,
            },
            Scored {
                id: 3,
                battle: 0.95,
                mv: 0.2,
            },
        ];
        let q = PokeNmsBattleEngine::build_queues(ScreenKind::BattleMoves, &[a, b, c, d], &scores);
        assert_eq!(q.rejected.len(), 2);
        assert_eq!(q.battle[0].id, 1);
        assert_eq!(q.mv[0].id, 2);
        assert!(q.battle.len() == 2);
        assert_eq!(q.battle[0].tie, TieKind::Decisive);
    }

    #[test]
    fn spatial_dedup_drops_overlapping_same_label_and_polarity_queues_differ() {
        let mut a = cand(0, "item_ball", 0.30);
        a.score_hint = 0.9;
        let mut b = cand(1, "item_ball", 0.31);
        b.score_hint = 0.5;
        let c = cand(2, "portal", 0.7);
        let scores = vec![
            Scored {
                id: 0,
                battle: 0.2,
                mv: 0.9,
            },
            Scored {
                id: 1,
                battle: 0.2,
                mv: 0.9,
            },
            Scored {
                id: 2,
                battle: 0.8,
                mv: 0.4,
            },
        ];
        let q = PokeNmsBattleEngine::build_queues(ScreenKind::FieldOverworld, &[a, b, c], &scores);
        assert_eq!(q.rejected.len(), 1);
        assert_eq!(q.rejected[0].0, 1);
        assert_eq!(q.battle[0].id, 2);
        assert_eq!(q.mv[0].id, 0);
    }

    #[test]
    fn low_visibility_requires_pre_scroll_and_nan_scores_dropped() {
        let mut a = cand(0, "Super Potion", 0.1);
        a.visible_ratio = 0.2;
        let b = cand(1, "Potion", 0.3);
        let scores = vec![
            Scored {
                id: 0,
                battle: 0.9,
                mv: 0.9,
            },
            Scored {
                id: 1,
                battle: f32::NAN,
                mv: 0.1,
            },
        ];
        let q = PokeNmsBattleEngine::build_queues(ScreenKind::BagScroll, &[a, b], &scores);
        assert!(q.battle[0].require_pre_scroll);
        assert_eq!(q.battle.len(), 1, "NaN-scored candidate dropped");
    }
}
