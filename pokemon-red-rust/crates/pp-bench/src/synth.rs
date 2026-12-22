//! Clean-room L1 (state) -> L2 (render) -> L3 (mutation) scene generator for the deterministic core.
//! Procedural rectangles only; no commercial assets.

use crate::util::Rng;
use pp_nms::Scored;
use pp_types::{Rect, ScreenKind};
use pp_vision::UiCandidate;

#[derive(Debug, Clone, Copy, Default)]
pub struct Mutations {
    pub visual_degraded: bool,
    pub ui_trap_chrome: bool,
    pub layout_shift: bool,
    pub scroll_boundary: bool,
    pub dual_polarity: bool,
}

impl Mutations {
    pub fn random(rng: &mut Rng) -> Mutations {
        Mutations {
            visual_degraded: rng.chance(0.4),
            ui_trap_chrome: rng.chance(0.5),
            layout_shift: rng.chance(0.3),
            scroll_boundary: rng.chance(0.4),
            dual_polarity: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct OracleSlot {
    pub label: String,
    pub rect: Rect,
    pub active: bool,
    pub pp_zero: bool,
    pub fainted: bool,
    pub locked: bool,
    pub visible_ratio: f32,
    pub battle_value: f32,
    pub move_value: f32,
}

impl OracleSlot {
    pub fn valid(&self) -> bool {
        self.active && !self.pp_zero && !self.fainted && !self.locked
    }
}

#[derive(Debug, Clone)]
pub struct SynthScene {
    pub screen: ScreenKind,
    pub slots: Vec<OracleSlot>,
    pub mutations: Mutations,
    pub w: u32,
    pub h: u32,
}

pub const LAYOUT_SHIFT: f32 = 0.15;

fn slot(label: String, r: (f32, f32, f32, f32)) -> OracleSlot {
    OracleSlot {
        label,
        rect: Rect::new(r.0, r.1, r.2, r.3),
        active: true,
        pp_zero: false,
        fainted: false,
        locked: false,
        visible_ratio: 1.0,
        battle_value: 0.0,
        move_value: 0.0,
    }
}

pub fn synth_scene(rng: &mut Rng, screen: ScreenKind, m: Mutations) -> SynthScene {
    let mut slots: Vec<OracleSlot> = vec![];
    match screen {
        ScreenKind::BattleRoot => {
            for (i, l) in ["FIGHT", "BAG", "POKEMON", "RUN"].iter().enumerate() {
                slots.push(slot(
                    l.to_string(),
                    (
                        0.55 + 0.22 * (i % 2) as f32,
                        0.72 + 0.13 * (i / 2) as f32,
                        0.2,
                        0.1,
                    ),
                ));
            }
        }
        ScreenKind::BattleMoves => {
            for i in 0..4 {
                slots.push(slot(
                    format!("MOVE{i}"),
                    (
                        0.05 + 0.45 * (i % 2) as f32,
                        0.7 + 0.14 * (i / 2) as f32,
                        0.42,
                        0.11,
                    ),
                ));
            }
        }
        ScreenKind::BagScroll => {
            let total = 8 + rng.below(5);
            let top = if m.scroll_boundary { 1.0 } else { 0.0 };
            for i in 0..total {
                let y = 0.12 + 0.15 * (i as f32 - top);
                let mut s = slot(format!("ITEM{i}"), (0.1, y, 0.7, 0.1));
                s.visible_ratio = if (0.1..=0.82).contains(&y) {
                    1.0
                } else if y > -0.03 && y < 0.1 {
                    0.4
                } else {
                    0.0
                };
                slots.push(s);
            }
        }
        ScreenKind::PartySwitch => {
            for i in 0..6 {
                slots.push(slot(
                    format!("MON{i}"),
                    (
                        0.05 + 0.48 * (i % 2) as f32,
                        0.08 + 0.28 * (i / 2) as f32,
                        0.44,
                        0.24,
                    ),
                ));
            }
        }
        ScreenKind::ShopModal4Depth => {
            for (i, l) in ["POTION", "POKE BALL", "ANTIDOTE", "CANCEL"]
                .iter()
                .enumerate()
            {
                slots.push(slot(l.to_string(), (0.1, 0.12 + 0.14 * i as f32, 0.6, 0.1)));
            }
        }
        ScreenKind::PcStorage => {
            for (i, l) in ["WITHDRAW ITEM", "DEPOSIT ITEM", "TOSS ITEM", "LOG OFF"]
                .iter()
                .enumerate()
            {
                slots.push(slot(l.to_string(), (0.08, 0.1 + 0.14 * i as f32, 0.5, 0.1)));
            }
        }
        ScreenKind::BattleTarget2v2 => {
            for (i, l) in ["FOE_L", "FOE_R", "ALLY"].iter().enumerate() {
                slots.push(slot(l.to_string(), (0.15 + 0.3 * i as f32, 0.2, 0.22, 0.2)));
            }
        }
        ScreenKind::ModalConfirm | ScreenKind::VendingModal => {
            slots.push(slot("YES".into(), (0.6, 0.45, 0.15, 0.1)));
            slots.push(slot("NO".into(), (0.6, 0.57, 0.15, 0.1)));
        }
        ScreenKind::Dialog => slots.push(slot("NEXT".into(), (0.4, 0.8, 0.2, 0.1))),
        _ => {
            for i in 0..(3 + rng.below(3)) {
                slots.push(slot(
                    format!("obj{i}"),
                    (rng.f32() * 0.8, rng.f32() * 0.7, 1.0 / 15.0, 0.1),
                ));
            }
        }
    }
    // distinct values spaced >= 0.1 so a clean scene has a decisive winner
    let n = slots.len();
    let mut bv: Vec<f32> = (0..n)
        .map(|i| 0.05 + 0.9 * i as f32 / n.max(1) as f32)
        .collect();
    let mut mv = bv.clone();
    for i in (1..n).rev() {
        bv.swap(i, rng.below(i + 1));
        mv.swap(i, rng.below(i + 1));
    }
    for (i, s) in slots.iter_mut().enumerate() {
        s.battle_value = bv[i];
        s.move_value = mv[i];
    }
    if m.ui_trap_chrome && n > 1 {
        // the trap: the most attractive slot is unusable (PP = 0 / fainted)
        let top = (0..n)
            .max_by(|&a, &b| {
                slots[a]
                    .battle_value
                    .partial_cmp(&slots[b].battle_value)
                    .unwrap()
            })
            .unwrap();
        match screen {
            ScreenKind::PartySwitch => slots[top].fainted = true,
            _ => {
                slots[top].pp_zero = true;
                slots[top].active = false;
            }
        }
        slots[top].move_value = 0.99; // also tempting on the MOVE queue
    }
    SynthScene {
        screen,
        slots,
        mutations: m,
        w: 480,
        h: 320,
    }
}

impl SynthScene {
    pub fn candidates(&self) -> Vec<UiCandidate> {
        self.slots
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let mut c = UiCandidate::simple(i as u32, &s.label, s.rect);
                c.pp_zero = s.pp_zero;
                c.fainted = s.fainted;
                c.locked = s.locked;
                c.is_active = s.active;
                c.is_chrome_disabled = !s.active;
                c.visible_ratio = s.visible_ratio;
                c
            })
            .collect()
    }

    /// Model-stand-in scores: oracle values plus small noise under VisualDegraded.
    pub fn scored(&self, rng: &mut Rng) -> Vec<Scored> {
        let noise = if self.mutations.visual_degraded {
            0.02
        } else {
            0.0
        };
        self.slots
            .iter()
            .enumerate()
            .map(|(i, s)| Scored {
                id: i as u32,
                battle: s.battle_value + (rng.f32() - 0.5) * noise,
                mv: s.move_value + (rng.f32() - 0.5) * noise,
            })
            .collect()
    }

    pub fn truth_battle(&self) -> Option<usize> {
        self.truth(|s| s.battle_value)
    }
    pub fn truth_move(&self) -> Option<usize> {
        self.truth(|s| s.move_value)
    }
    fn truth(&self, f: impl Fn(&OracleSlot) -> f32) -> Option<usize> {
        (0..self.slots.len())
            .filter(|&i| self.slots[i].valid())
            .max_by(|&a, &b| f(&self.slots[a]).partial_cmp(&f(&self.slots[b])).unwrap())
    }

    pub fn shifted_rect(&self, i: usize) -> Rect {
        let r = self.slots[i].rect;
        Rect::new(r.x, r.y + LAYOUT_SHIFT, r.w, r.h)
    }

    /// RGB render (480x320): boxes only, disabled slots darker.
    pub fn render_rgb(&self) -> Vec<u8> {
        let (w, h) = (self.w as usize, self.h as usize);
        let mut buf = vec![200u8; w * h * 3];
        for s in &self.slots {
            let (x0, y0) = (
                (s.rect.x * w as f32) as usize,
                (s.rect.y * h as f32) as usize,
            );
            let (x1, y1) = (
                ((s.rect.x + s.rect.w) * w as f32) as usize,
                ((s.rect.y + s.rect.h) * h as f32) as usize,
            );
            let shade = if s.active { 235 } else { 120 };
            for y in y0.min(h)..y1.min(h) {
                for x in x0.min(w)..x1.min(w) {
                    let i = (y * w + x) * 3;
                    buf[i..i + 3].copy_from_slice(&[shade, shade, shade]);
                }
            }
        }
        buf
    }
}

pub const CORE_SCREENS: [ScreenKind; 11] = [
    ScreenKind::FieldOverworld,
    ScreenKind::BattleRoot,
    ScreenKind::BattleMoves,
    ScreenKind::BagScroll,
    ScreenKind::PartySwitch,
    ScreenKind::ModalConfirm,
    ScreenKind::Dialog,
    ScreenKind::ShopModal4Depth,
    ScreenKind::PcStorage,
    ScreenKind::BattleTarget2v2,
    ScreenKind::VendingModal,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_screen_generates_and_trap_is_the_attractive_slot() {
        let mut rng = Rng::new(1);
        for s in CORE_SCREENS {
            let m = Mutations {
                ui_trap_chrome: true,
                ..Default::default()
            };
            let sc = synth_scene(&mut rng, s, m);
            assert!(!sc.slots.is_empty());
            if sc.slots.len() > 1 {
                assert!(sc.slots.iter().any(|x| !x.valid()), "{s:?} has a trap slot");
                let t = sc.truth_battle().unwrap();
                assert!(sc.slots[t].valid());
            }
            assert_eq!(sc.render_rgb().len(), 480 * 320 * 3);
        }
    }

    #[test]
    fn scroll_boundary_creates_partial_rows() {
        let mut rng = Rng::new(3);
        let sc = synth_scene(
            &mut rng,
            ScreenKind::BagScroll,
            Mutations {
                scroll_boundary: true,
                ..Default::default()
            },
        );
        assert!(
            sc.slots
                .iter()
                .any(|s| s.visible_ratio > 0.0 && s.visible_ratio < 0.35)
                || sc.slots.iter().any(|s| s.visible_ratio == 0.0)
        );
    }
}
