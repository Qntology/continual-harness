//! TacticalAssign: Format Gate -> double-centred score matrix -> exclusive assignment,
//! 2v2 [move x target] assignment, and the flicker-free StickyNumberer.

use crate::ruleset::*;
use pp_types::{Rect, Ruleset};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;

pub const ABSENT: f32 = -1.0;
pub const NONE_CLASS_TAU_NULL: f32 = 0.48;

pub type Assignment = Vec<Option<(usize, f32, f32)>>;

fn present(v: f32) -> bool {
    v.is_finite() && v >= 0.0
}

/// Removes row/column means over present cells; absent cells stay `ABSENT`.
pub fn double_center(raw: &[Vec<f32>]) -> Vec<Vec<f32>> {
    let fields = raw.len();
    if fields == 0 {
        return vec![];
    }
    let lines = raw.iter().map(Vec::len).max().unwrap_or(0);
    let mut out = vec![vec![ABSENT; lines]; fields];
    if lines == 0 {
        return out;
    }
    let (mut ls, mut lc) = (vec![0f32; lines], vec![0usize; lines]);
    let (mut fs, mut fc) = (vec![0f32; fields], vec![0usize; fields]);
    let (mut gs, mut gc) = (0f32, 0usize);
    for (f, row) in raw.iter().enumerate() {
        for (l, &v) in row.iter().enumerate() {
            if !present(v) {
                continue;
            }
            ls[l] += v;
            lc[l] += 1;
            fs[f] += v;
            fc[f] += 1;
            gs += v;
            gc += 1;
        }
    }
    let gm = if gc > 0 { gs / gc as f32 } else { 0.0 };
    for (f, row) in raw.iter().enumerate() {
        for (l, &v) in row.iter().enumerate() {
            if !present(v) {
                continue;
            }
            let lm = if lc[l] > 1 { ls[l] / lc[l] as f32 } else { gm };
            let fm = if fc[f] > 1 { fs[f] / fc[f] as f32 } else { gm };
            out[f][l] = v - lm - fm + gm;
        }
    }
    out
}

/// Like `double_center` but a lone present cell keeps its raw value.
pub fn double_center_guarded(raw: &[Vec<f32>]) -> Vec<Vec<f32>> {
    let cells: Vec<(usize, usize, f32)> = raw
        .iter()
        .enumerate()
        .flat_map(|(f, r)| {
            r.iter()
                .enumerate()
                .filter(|(_, &v)| present(v))
                .map(move |(l, &v)| (f, l, v))
        })
        .collect();
    if cells.len() == 1 {
        let lines = raw.iter().map(Vec::len).max().unwrap_or(0);
        let mut out = vec![vec![ABSENT; lines]; raw.len()];
        out[cells[0].0][cells[0].1] = cells[0].2;
        return out;
    }
    double_center(raw)
}

/// Augment with a virtual NONE row/column so pure-noise rows cannot win by residual alone.
pub fn double_center_with_none(raw: &[Vec<f32>], tau_null: f32) -> Vec<Vec<f32>> {
    let lines = raw.iter().map(Vec::len).max().unwrap_or(0);
    if raw.is_empty() || lines == 0 {
        return vec![];
    }
    let mut aug: Vec<Vec<f32>> = raw
        .iter()
        .map(|row| {
            let mut r = row.clone();
            r.resize(lines, ABSENT);
            r.push(tau_null);
            r
        })
        .collect();
    aug.push(vec![tau_null; lines + 1]);
    let c = double_center(&aug);
    let none_row = c[raw.len()].clone();
    c.into_iter()
        .take(raw.len())
        .map(|row| {
            let abstain = row[lines];
            (0..lines)
                .map(|l| {
                    if row[l] != ABSENT && row[l] > abstain && row[l] > none_row[l] {
                        row[l]
                    } else {
                        ABSENT
                    }
                })
                .collect()
        })
        .collect()
}

/// Each line goes to at most one field; fields processed by descending best score.
/// `abs_threshold`: cells at or below are not candidates (use 0.0 on centred matrices... and -1 excludes ABSENT).
pub fn exclusive_assign_by_score(m: &[Vec<f32>], abs_threshold: f32) -> Assignment {
    let mut cells: Vec<(usize, usize, f32)> = vec![];
    for (f, row) in m.iter().enumerate() {
        for (l, &v) in row.iter().enumerate() {
            if v.is_finite() && v != ABSENT && v > abs_threshold {
                cells.push((f, l, v));
            }
        }
    }
    cells.sort_by(|a, b| {
        b.2.partial_cmp(&a.2)
            .unwrap_or(Ordering::Equal)
            .then(a.0.cmp(&b.0))
            .then(a.1.cmp(&b.1))
    });
    let mut out: Assignment = vec![None; m.len()];
    let mut used_lines = std::collections::HashSet::new();
    for (f, l, v) in cells {
        if out[f].is_some() || used_lines.contains(&l) {
            continue;
        }
        // margin vs the best still-valid alternative in the same row
        let alt = m[f]
            .iter()
            .enumerate()
            .filter(|(j, &x)| *j != l && x.is_finite() && x != ABSENT && x > abs_threshold)
            .map(|(_, &x)| x)
            .fold(f32::NEG_INFINITY, f32::max);
        let margin = if alt.is_finite() { v - alt } else { v };
        out[f] = Some((l, v, margin));
        used_lines.insert(l);
    }
    out
}

// ----------------------------------------------------------------------------- moves
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MoveSlot {
    pub name: String,
    pub mtype: PType,
    pub power: u32,
    pub priority: i8,
    pub status_move: bool,
    /// `None` = PP unknown (not visible); `Some(0)` = exhausted.
    pub pp: Option<u8>,
    pub locked: bool,
    pub spread: SpreadKind,
    pub ohko: bool,
}

impl MoveSlot {
    pub fn damage(name: &str, mtype: PType, power: u32) -> MoveSlot {
        MoveSlot {
            name: name.into(),
            mtype,
            power,
            priority: 0,
            status_move: false,
            pp: Some(10),
            locked: false,
            spread: SpreadKind::Single,
            ohko: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Defender {
    pub types: (PType, Option<PType>),
    pub ability: Ability,
    pub hp_frac: f32,
    pub fainted: bool,
    pub is_ally: bool,
    pub frozen: bool,
    pub protecting: bool,
}

impl Defender {
    pub fn foe(t1: PType, t2: Option<PType>, ability: Ability) -> Defender {
        Defender {
            types: (t1, t2),
            ability,
            hp_frac: 1.0,
            fainted: false,
            is_ally: false,
            frozen: false,
            protecting: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TacticalRole {
    MainNuke,
    PriorityFinisher,
    StatSupport,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateReason {
    PpZero,
    Locked,
    Immune,
    OhkoBlocked,
    AllyHitUnsafe,
    Fainted,
}

/// [PHASE B - FORMAT GATE] structural rejection before any matrix is built.
pub fn format_gate_move(
    rs: Ruleset,
    mv: &MoveSlot,
    foes: &[&Defender],
    allies: &[&Defender],
) -> Option<GateReason> {
    if mv.pp == Some(0) {
        return Some(GateReason::PpZero);
    }
    if mv.locked {
        return Some(GateReason::Locked);
    }
    if !mv.status_move {
        let alive: Vec<&&Defender> = foes.iter().filter(|d| !d.fainted).collect();
        if !alive.is_empty() {
            let all_immune = alive.iter().all(|d| move_vs(rs, mv, d) == 0.0);
            if all_immune {
                return Some(GateReason::Immune);
            }
        }
        if mv.ohko && alive.iter().all(|d| sturdy_blocks_ohko(rs, d.ability)) && !alive.is_empty() {
            return Some(GateReason::OhkoBlocked);
        }
        if mv.spread == SpreadKind::AllField {
            for a in allies.iter().filter(|a| !a.fainted) {
                let ally_immune = move_vs(rs, mv, a) == 0.0;
                if !ally_immune && !a.protecting {
                    return Some(GateReason::AllyHitUnsafe);
                }
            }
        }
    }
    None
}

/// Type * ability multiplier of `mv` against one defender (0.0 = no effect).
pub fn move_vs(rs: Ruleset, mv: &MoveSlot, d: &Defender) -> f32 {
    if let Some(z) = ability_immunity(
        rs,
        d.ability,
        mv.mtype,
        AttackCtx {
            defender_frozen: d.frozen,
            is_will_o_wisp: false,
        },
    ) {
        return z;
    }
    dual_effectiveness(rs, mv.mtype, d.types.0, d.types.1)
        * ability_damage_mult(d.ability, mv.mtype)
}

fn role_affinity(
    rs: Ruleset,
    role: TacticalRole,
    mv: &MoveSlot,
    foe: &Defender,
    foes_alive: u8,
) -> f32 {
    let eff = move_vs(rs, mv, foe) * spread_multiplier(rs, mv.spread, foes_alive);
    let dmg = (mv.power as f32 / 150.0) * eff;
    match role {
        TacticalRole::MainNuke => {
            if mv.status_move {
                0.05
            } else {
                0.1 + dmg.min(2.0)
            }
        }
        TacticalRole::PriorityFinisher => {
            if mv.status_move {
                0.05
            } else {
                0.05 + (mv.priority.max(0) as f32) * 0.6
                    + dmg.min(2.0) * 0.4 * if foe.hp_frac < 0.4 { 1.5 } else { 1.0 }
            }
        }
        TacticalRole::StatSupport => {
            if mv.status_move {
                0.9
            } else {
                0.08
            }
        }
    }
}

/// Role x move-slot assignment; gated slots are ABSENT across every row.
pub fn assign_roles_to_moves(
    rs: Ruleset,
    roles: &[TacticalRole],
    moves: &[MoveSlot],
    foe: &Defender,
    foes_alive: u8,
    allies: &[&Defender],
) -> (Vec<Vec<f32>>, Vec<Vec<f32>>, Assignment) {
    let foes = [foe];
    let gates: Vec<Option<GateReason>> = moves
        .iter()
        .map(|m| format_gate_move(rs, m, &foes, allies))
        .collect();
    let raw: Vec<Vec<f32>> = roles
        .iter()
        .map(|&r| {
            moves
                .iter()
                .enumerate()
                .map(|(i, m)| {
                    if gates[i].is_some() {
                        ABSENT
                    } else {
                        role_affinity(rs, r, m, foe, foes_alive)
                    }
                })
                .collect()
        })
        .collect();
    let centred = double_center(&raw);
    let assign = exclusive_assign_by_score(&centred, 0.0);
    (raw, centred, assign)
}

/// 2v2: matrix[move][target]; ally columns only for all-field moves; gated moves are ABSENT.
pub fn assign_move_targets(
    rs: Ruleset,
    moves: &[MoveSlot],
    targets: &[Defender],
) -> (Vec<Vec<f32>>, Option<(usize, usize, f32)>) {
    let foes: Vec<&Defender> = targets.iter().filter(|t| !t.is_ally).collect();
    let allies: Vec<&Defender> = targets.iter().filter(|t| t.is_ally).collect();
    let foes_alive = foes.iter().filter(|f| !f.fainted).count() as u8;
    let mut m = vec![vec![ABSENT; targets.len()]; moves.len()];
    for (i, mv) in moves.iter().enumerate() {
        if format_gate_move(rs, mv, &foes, &allies).is_some() {
            continue;
        }
        for (j, t) in targets.iter().enumerate() {
            if t.fainted || (t.is_ally && mv.spread != SpreadKind::AllField) {
                continue;
            }
            if t.is_ally {
                continue;
            }
            let eff = move_vs(rs, mv, t);
            if eff == 0.0 {
                continue;
            }
            m[i][j] = (mv.power as f32 / 100.0)
                * eff
                * spread_multiplier(rs, mv.spread, foes_alive)
                * if t.hp_frac < 0.35 { 1.2 } else { 1.0 };
        }
    }
    let mut best: Option<(usize, usize, f32)> = None;
    for (i, row) in m.iter().enumerate() {
        for (j, &v) in row.iter().enumerate() {
            if v != ABSENT && best.map_or(true, |b| v > b.2) {
                best = Some((i, j, v));
            }
        }
    }
    (m, best)
}

// ----------------------------------------------------------------------------- StickyNumberer
pub const MAX_NUMBERED: usize = 9;
pub const TRACK_IOU: f32 = 0.45;
pub const TRACK_CENTER: f32 = 0.06;
pub const SNAP_DISTANCE: f32 = 0.12;
pub const EVENT_CONFIRM_SCANS: u32 = 2;

#[derive(Debug, Clone, Copy)]
pub struct StickyConfig {
    pub occlusion_grace_ms: i64,
    pub min_survival_ratio: f32,
    pub rect_ema_alpha: f32,
}

impl Default for StickyConfig {
    fn default() -> Self {
        StickyConfig {
            occlusion_grace_ms: 600,
            min_survival_ratio: 0.30,
            rect_ema_alpha: 0.35,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct RegionIn {
    pub rect: Rect,
    /// Transient candidate (particles, one-tick effects): numbered only after repeated scans.
    pub is_event: bool,
}

#[derive(Debug, Clone, Default)]
pub struct FrameCtx {
    pub screen_key: String,
    pub now_ms: i64,
    pub scrolled: bool,
    /// Bit n set = number n (1..=9) is locked (spoken / armed).
    pub locked_numbers: u16,
}

#[derive(Debug, Clone)]
struct Lease {
    number: u8,
    rect: Rect,
    last_seen_ms: i64,
}

#[derive(Debug, Clone)]
struct Pending {
    rect: Rect,
    scans: u32,
}

#[derive(Debug, Default)]
pub struct StickyNumberer {
    cfg: StickyConfig,
    screen_key: Option<String>,
    leases: Vec<Lease>,
    pending: Vec<Pending>,
}

fn same_track(a: &Rect, b: &Rect) -> Option<f32> {
    let iou = a.iou(b);
    let cd = a.center_distance(b);
    if iou >= TRACK_IOU || cd <= TRACK_CENTER {
        Some(iou + (1.0 - cd).max(0.0) * 0.01)
    } else {
        None
    }
}

impl StickyNumberer {
    pub fn new(cfg: StickyConfig) -> Self {
        StickyNumberer {
            cfg,
            ..Default::default()
        }
    }

    pub fn number_of(&self, i: usize, assigned: &[Option<u8>]) -> Option<u8> {
        assigned.get(i).copied().flatten()
    }

    /// Returns the 1..=9 number per input region (None = unnumbered / `#0` bank overflow / unconfirmed event).
    pub fn update(&mut self, regions: &[RegionIn], ctx: &FrameCtx) -> Vec<Option<u8>> {
        if self.screen_key.as_deref() != Some(ctx.screen_key.as_str()) {
            self.screen_key = Some(ctx.screen_key.clone());
            self.leases.clear();
            self.pending.clear();
        }
        let mut out: Vec<Option<u8>> = vec![None; regions.len()];
        let mut lease_used = vec![false; self.leases.len()];
        let mut region_taken = vec![false; regions.len()];
        // 1. match leases to regions, best score first
        let mut pairs: Vec<(f32, usize, usize)> = vec![];
        for (li, l) in self.leases.iter().enumerate() {
            for (ri, r) in regions.iter().enumerate() {
                if let Some(s) = same_track(&l.rect, &r.rect) {
                    pairs.push((s, li, ri));
                }
            }
        }
        pairs.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(Ordering::Equal));
        for (_, li, ri) in pairs {
            if lease_used[li] || region_taken[ri] {
                continue;
            }
            lease_used[li] = true;
            region_taken[ri] = true;
            let l = &mut self.leases[li];
            let r = regions[ri].rect;
            if l.rect.center_distance(&r) > SNAP_DISTANCE {
                l.rect = r;
            } else {
                let a = self.cfg.rect_ema_alpha;
                l.rect = Rect::new(
                    l.rect.x * (1.0 - a) + r.x * a,
                    l.rect.y * (1.0 - a) + r.y * a,
                    l.rect.w * (1.0 - a) + r.w * a,
                    l.rect.h * (1.0 - a) + r.h * a,
                );
            }
            l.last_seen_ms = ctx.now_ms;
            out[ri] = Some(l.number);
        }
        // 2. expire unseen leases
        let mut keep: Vec<Lease> = vec![];
        for (li, l) in self.leases.iter().enumerate() {
            let locked = ctx.locked_numbers & (1u16 << l.number) != 0;
            if lease_used[li] || locked {
                keep.push(l.clone());
            } else if !ctx.scrolled && ctx.now_ms - l.last_seen_ms <= self.cfg.occlusion_grace_ms {
                keep.push(l.clone());
            }
        }
        self.leases = keep;
        // 3. new regions: events need repeated scans; others get the smallest free number in reading order
        let mut new_idx: Vec<usize> = (0..regions.len()).filter(|&i| !region_taken[i]).collect();
        new_idx.sort_by(|&a, &b| {
            let (ra, rb) = (&regions[a].rect, &regions[b].rect);
            let (ca, cb) = (ra.center(), rb.center());
            if (ca.1 - cb.1).abs() < 0.045 {
                ca.0.partial_cmp(&cb.0).unwrap_or(Ordering::Equal)
            } else {
                ca.1.partial_cmp(&cb.1).unwrap_or(Ordering::Equal)
            }
        });
        let mut seen_pending = vec![false; self.pending.len()];
        for ri in new_idx {
            let r = &regions[ri];
            if r.is_event {
                let mut matched = None;
                for (pi, p) in self.pending.iter().enumerate() {
                    if !seen_pending[pi] && same_track(&p.rect, &r.rect).is_some() {
                        matched = Some(pi);
                        break;
                    }
                }
                let scans = match matched {
                    Some(pi) => {
                        seen_pending[pi] = true;
                        self.pending[pi].scans += 1;
                        self.pending[pi].rect = r.rect;
                        self.pending[pi].scans
                    }
                    None => {
                        self.pending.push(Pending {
                            rect: r.rect,
                            scans: 1,
                        });
                        seen_pending.push(true);
                        1
                    }
                };
                if scans < EVENT_CONFIRM_SCANS {
                    continue;
                }
            }
            let used: u16 = self.leases.iter().fold(0u16, |m, l| m | (1 << l.number));
            if let Some(n) = (1..=MAX_NUMBERED as u8)
                .find(|n| used & (1u16 << n) == 0 && ctx.locked_numbers & (1u16 << n) == 0)
            {
                self.leases.push(Lease {
                    number: n,
                    rect: r.rect,
                    last_seen_ms: ctx.now_ms,
                });
                out[ri] = Some(n);
            }
        }
        // drop pending that vanished
        let mut idx = 0;
        self.pending.retain(|_| {
            let k = seen_pending.get(idx).copied().unwrap_or(false);
            idx += 1;
            k
        });
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pp_types::Ruleset::{Gen1, Gen3};

    fn mv(name: &str, t: PType, p: u32) -> MoveSlot {
        MoveSlot::damage(name, t, p)
    }

    #[test]
    fn double_center_matches_known_example() {
        let raw = vec![vec![1.0, 3.0], vec![2.0, 6.0]];
        let c = double_center(&raw);
        let sum_rows: f32 = c[0].iter().sum();
        assert!(sum_rows.abs() < 1e-5);
        let cg = double_center_guarded(&[vec![0.7]]);
        assert_eq!(cg[0][0], 0.7);
        let n = double_center_with_none(&[vec![0.9, ABSENT], vec![0.1, 0.1]], NONE_CLASS_TAU_NULL);
        assert_eq!(n.len(), 2);
    }

    #[test]
    fn pp_zero_slot_is_absent_everywhere_and_remaining_slots_are_exclusive() {
        let mut moves = vec![
            mv("Hydro Pump", PType::Water, 120),
            mv("Quick Attack", PType::Normal, 40),
            mv("Calm Mind", PType::Psychic, 0),
            mv("Ice Beam", PType::Ice, 95),
        ];
        moves[0].pp = Some(0);
        moves[1].priority = 1;
        moves[2].status_move = true;
        let foe = Defender::foe(PType::Fire, None, Ability::None);
        let roles = [
            TacticalRole::MainNuke,
            TacticalRole::PriorityFinisher,
            TacticalRole::StatSupport,
        ];
        let (_raw, centred, assign) = assign_roles_to_moves(Gen3, &roles, &moves, &foe, 1, &[]);
        for row in &centred {
            assert_eq!(row[0], ABSENT, "PP=0 column must be isolated");
        }
        let cols: Vec<usize> = assign.iter().flatten().map(|a| a.0).collect();
        let mut dedup = cols.clone();
        dedup.sort();
        dedup.dedup();
        assert_eq!(cols.len(), dedup.len(), "1:1 exclusive");
        assert!(!cols.contains(&0));
        assert!(assign.iter().flatten().all(|a| a.1 > 0.0));
        assert_eq!(assign.iter().flatten().count(), 3);
    }

    #[test]
    fn format_gate_reasons() {
        let foes_lev = Defender::foe(PType::Psychic, None, Ability::Levitate);
        let eq = mv("Earthquake", PType::Ground, 100);
        assert_eq!(
            format_gate_move(Gen3, &eq, &[&foes_lev], &[]),
            Some(GateReason::Immune)
        );
        let mut locked = mv("Outrage", PType::Dragon, 90);
        locked.locked = true;
        assert_eq!(
            format_gate_move(Gen3, &locked, &[], &[]),
            Some(GateReason::Locked)
        );
        let mut ohko = mv("Sheer Cold", PType::Ice, 0);
        ohko.ohko = true;
        let sturdy = Defender::foe(PType::Rock, None, Ability::Sturdy);
        assert_eq!(
            format_gate_move(Gen3, &ohko, &[&sturdy], &[]),
            Some(GateReason::OhkoBlocked)
        );
        // Gen1: ghost -> psychic is 0x
        let gh = mv("Lick", PType::Ghost, 20);
        let psy = Defender::foe(PType::Psychic, None, Ability::None);
        assert_eq!(
            format_gate_move(Gen1, &gh, &[&psy], &[]),
            Some(GateReason::Immune)
        );
        assert_eq!(format_gate_move(Gen3, &gh, &[&psy], &[]), None);
    }

    #[test]
    fn doubles_all_field_ally_safety_and_spread_halving() {
        let foe_a = Defender::foe(PType::Steel, Some(PType::Psychic), Ability::Levitate); // Metagross-like
        let foe_b = Defender::foe(PType::Rock, Some(PType::Psychic), Ability::Levitate);
        let ally_ground = Defender {
            is_ally: true,
            ..Defender::foe(PType::Normal, None, Ability::None)
        };
        let eq = {
            let mut m = mv("Earthquake", PType::Ground, 100);
            m.spread = SpreadKind::AllField;
            m
        };
        // ally takes EQ and is neither immune nor protecting -> gate blocks
        assert_eq!(
            format_gate_move(Gen3, &eq, &[&foe_a], &[&ally_ground]),
            Some(GateReason::Immune)
        ); // all foes levitate -> immune first
        let foe_c = Defender::foe(PType::Fire, None, Ability::None);
        assert_eq!(
            format_gate_move(Gen3, &eq, &[&foe_c], &[&ally_ground]),
            Some(GateReason::AllyHitUnsafe)
        );
        let ally_fly = Defender {
            is_ally: true,
            ..Defender::foe(PType::Flying, None, Ability::None)
        };
        assert_eq!(format_gate_move(Gen3, &eq, &[&foe_c], &[&ally_fly]), None);

        let mut surf = mv("Surf", PType::Water, 95);
        surf.spread = SpreadKind::SpreadFoes;
        let single = mv("Water Pulse", PType::Water, 95);
        let targets = vec![
            foe_c.clone(),
            Defender::foe(PType::Fire, None, Ability::None),
            ally_fly.clone(),
        ];
        let (m, best) = assign_move_targets(Gen3, &[surf.clone(), single.clone()], &targets);
        assert!(
            (m[0][0] * 2.0 - m[1][0]).abs() < 1e-4,
            "spread move halved with 2 foes: {m:?}"
        );
        assert_eq!(m[0][2], ABSENT, "ally never a target of a foe-spread move");
        assert!(best.is_some());
        let _ = (foe_b,);
    }

    fn r(x: f32, y: f32) -> RegionIn {
        RegionIn {
            rect: Rect::new(x, y, 0.2, 0.08),
            is_event: false,
        }
    }

    #[test]
    fn sticky_numbers_survive_jitter_occlusion_and_locks() {
        let mut s = StickyNumberer::new(StickyConfig::default());
        let regs = vec![r(0.1, 0.1), r(0.1, 0.3), r(0.1, 0.5)];
        let c = |t| FrameCtx {
            screen_key: "bag".into(),
            now_ms: t,
            scrolled: false,
            locked_numbers: 0,
        };
        let n0 = s.update(&regs, &c(0));
        assert_eq!(n0, vec![Some(1), Some(2), Some(3)]);
        // +-0.004 line jitter
        let jit = vec![r(0.1, 0.104), r(0.1, 0.296), r(0.1, 0.504)];
        assert_eq!(s.update(&jit, &c(100)), n0);
        // second row occluded for 500ms (< 600)
        let occ = vec![r(0.1, 0.1), r(0.1, 0.5)];
        let n = s.update(&occ, &c(600));
        assert_eq!(n, vec![Some(1), Some(3)]);
        let back = s.update(&regs, &c(700));
        assert_eq!(back, n0, "number must come back");
        // layout shift (> SNAP) keeps number via snap-to-new? different place -> new track; scrolled frees
        let mut sc = c(800);
        sc.scrolled = true;
        let only = vec![r(0.1, 0.1)];
        s.update(&only, &sc);
        let after = s.update(&vec![r(0.1, 0.1), r(0.1, 0.7)], &c(900));
        assert_eq!(after[0], Some(1));
        assert_eq!(after[1], Some(2), "freed number is reused after scroll");
    }

    #[test]
    fn sticky_locked_number_not_given_away_and_event_needs_two_scans() {
        let mut s = StickyNumberer::new(StickyConfig::default());
        let mut ctx = FrameCtx {
            screen_key: "a".into(),
            now_ms: 0,
            scrolled: false,
            locked_numbers: 1 << 1,
        };
        let out = s.update(&[r(0.1, 0.1)], &ctx);
        assert_eq!(out, vec![Some(2)], "locked #1 is skipped");
        ctx.now_ms = 10;
        let ev = RegionIn {
            rect: Rect::new(0.6, 0.6, 0.05, 0.05),
            is_event: true,
        };
        let o1 = s.update(&[r(0.1, 0.1), ev], &ctx);
        assert_eq!(o1[1], None, "single-tick particle gets no number");
        ctx.now_ms = 20;
        let o2 = s.update(&[r(0.1, 0.1), ev], &ctx);
        assert!(o2[1].is_some(), "confirmed after 2 scans");
        // a particle that disappears never gets a number
        let mut s2 = StickyNumberer::new(StickyConfig::default());
        let c0 = FrameCtx {
            screen_key: "z".into(),
            ..Default::default()
        };
        assert_eq!(s2.update(&[ev], &c0), vec![None]);
        assert_eq!(s2.update(&[], &c0), Vec::<Option<u8>>::new());
        assert_eq!(s2.update(&[ev], &c0), vec![None]);
    }

    #[test]
    fn more_than_nine_overflows_to_none() {
        let mut s = StickyNumberer::new(StickyConfig::default());
        let regs: Vec<RegionIn> = (0..11)
            .map(|i| r(0.05 * (i % 2) as f32, 0.08 * i as f32))
            .collect();
        let ctx = FrameCtx {
            screen_key: "list".into(),
            ..Default::default()
        };
        let out = s.update(&regs, &ctx);
        assert_eq!(out.iter().flatten().count(), 9);
        assert!(out[9].is_none() && out[10].is_none());
    }
}
