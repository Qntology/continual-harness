//! MacroStepper, pointer transactions, bike macros and gym puzzle trackers.

use pp_nms::ObstacleKind;
use pp_types::{Button, Rect};
use pp_vision::DELTA_MOVE_TOL;
use std::collections::{HashMap, HashSet};

// ----------------------------------------------------------------------------- stepper
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expect {
    MustChange,
    MayNotChange,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MicroStep {
    pub button: Button,
    pub expect: Expect,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StepObservation {
    pub frame_delta: f32,
    pub surface_ok: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AbortReason {
    SurfaceChanged { at: usize },
    NoChange { at: usize },
}

#[derive(Debug, Clone, PartialEq)]
pub struct MacroResult {
    pub executed: usize,
    pub aborted: Option<AbortReason>,
}

/// D-pad pulses for a cursor move: (col, row) -> (col, row).
pub fn dpad_pulses(from: (i32, i32), to: (i32, i32)) -> Vec<Button> {
    let mut v = vec![];
    let dc = to.0 - from.0;
    let dr = to.1 - from.1;
    v.extend(
        std::iter::repeat(if dc >= 0 { Button::Right } else { Button::Left })
            .take(dc.unsigned_abs() as usize),
    );
    v.extend(
        std::iter::repeat(if dr >= 0 { Button::Down } else { Button::Up })
            .take(dr.unsigned_abs() as usize),
    );
    v
}

pub fn to_micro_steps(buttons: &[Button], expect: Expect) -> Vec<MicroStep> {
    buttons
        .iter()
        .map(|&button| MicroStep { button, expect })
        .collect()
}

/// Run micro steps; never continue past a failed pre/post condition.
pub fn run_macro<F: FnMut(&MicroStep) -> StepObservation>(
    steps: &[MicroStep],
    mut exec: F,
) -> MacroResult {
    for (i, s) in steps.iter().enumerate() {
        let o = exec(s);
        if !o.surface_ok {
            return MacroResult {
                executed: i + 1,
                aborted: Some(AbortReason::SurfaceChanged { at: i }),
            };
        }
        if s.expect == Expect::MustChange && o.frame_delta < DELTA_MOVE_TOL {
            return MacroResult {
                executed: i + 1,
                aborted: Some(AbortReason::NoChange { at: i }),
            };
        }
    }
    MacroResult {
        executed: steps.len(),
        aborted: None,
    }
}

// ----------------------------------------------------------------------------- web pointer
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CcKind {
    App,
    Web,
}

/// Keeps App (emulator) and Web (Showdown) statistics / ghosts / choice histories apart.
pub fn normalize_cc(kind: CcKind, key: &str) -> String {
    match kind {
        CcKind::App => format!("app:{key}"),
        CcKind::Web => format!("web:{key}"),
    }
}

#[derive(Debug)]
pub struct PointerTransaction {
    origin: (f32, f32),
    pub pos: (f32, f32),
    pub cancelled: bool,
}

impl PointerTransaction {
    pub fn begin(origin: (f32, f32)) -> Self {
        PointerTransaction {
            origin,
            pos: origin,
            cancelled: false,
        }
    }
    pub fn move_to(&mut self, p: (f32, f32)) {
        self.pos = p;
    }
    /// Cancelled transactions restore the pointer to its origin.
    pub fn cancel(&mut self) -> (f32, f32) {
        self.cancelled = true;
        self.pos = self.origin;
        self.pos
    }
}

/// Recursive 3x3 subdivision to the centre cell; `depth` 0 = the rect centre.
pub fn grid_subrect(r: &Rect, depth: u32) -> Rect {
    let mut cur = *r;
    for _ in 0..depth {
        cur = Rect::new(
            cur.x + cur.w / 3.0,
            cur.y + cur.h / 3.0,
            cur.w / 3.0,
            cur.h / 3.0,
        );
    }
    cur
}

// ----------------------------------------------------------------------------- bikes
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bike {
    Mach,
    Acro,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BikeStep {
    Press(Button),
    HoldB {
        ms: u32,
    },
    /// Stationary B plus a vertical direction tapped together.
    TapWith {
        a: Button,
        b: Button,
    },
}

pub fn required_bike(kind: ObstacleKind) -> Option<Bike> {
    match kind {
        ObstacleKind::MachSlope => Some(Bike::Mach),
        ObstacleKind::AcroRail => Some(Bike::Acro),
        _ => None,
    }
}

/// Mach: keep accelerating in one direction with no pause (slowing or stopping makes you slip).
pub fn mach_sprint(dir: Button, tiles: usize) -> Vec<BikeStep> {
    vec![BikeStep::Press(dir); 0]
        .into_iter()
        .chain((0..tiles).map(|_| BikeStep::Press(dir)))
        .collect()
}

/// Acro bunny hop up a rock slope: hold B at least 2 s while facing the slope.
pub fn acro_bunny_hop(dir: Button) -> Vec<BikeStep> {
    vec![BikeStep::Press(dir), BikeStep::HoldB { ms: 2100 }]
}

/// Acro sideways hop onto a white rail: stop first, then B + vertical tapped together.
pub fn acro_sideways_hop(vertical: Button) -> Vec<BikeStep> {
    vec![
        BikeStep::Press(Button::Wait),
        BikeStep::TapWith {
            a: Button::B,
            b: vertical,
        },
    ]
}

// ----------------------------------------------------------------------------- puzzles
/// Vermilion Gym: 3 rows x 5 cols of trash cans, first switch on a checkerboard-even can (8 of 15),
/// the second switch is orthogonally adjacent to the first. A wrong second pick resets the first.
#[derive(Debug, Default)]
pub struct VermilionTrash {
    pub first: Option<(u32, u32)>,
    checked_first: HashSet<(u32, u32)>,
    wrong_second: HashSet<(u32, u32)>,
}

pub const TRASH_COLS: u32 = 5;
pub const TRASH_ROWS: u32 = 3;

impl VermilionTrash {
    pub fn even_cans() -> Vec<(u32, u32)> {
        let mut v = vec![];
        for r in 0..TRASH_ROWS {
            for c in 0..TRASH_COLS {
                if (c + r) % 2 == 0 {
                    v.push((c, r));
                }
            }
        }
        v
    }
    /// Top-left first, then the remaining even cans in reading order.
    pub fn next_first_candidate(&self) -> Option<(u32, u32)> {
        Self::even_cans()
            .into_iter()
            .find(|c| !self.checked_first.contains(c))
    }
    pub fn report_first(&mut self, can: (u32, u32), found: bool) {
        self.checked_first.insert(can);
        if found {
            self.first = Some(can);
        }
    }
    pub fn second_candidates(&self) -> Vec<(u32, u32)> {
        let Some((c, r)) = self.first else {
            return vec![];
        };
        let mut v = vec![];
        for (dc, dr) in [(0i32, -1i32), (0, 1), (-1, 0), (1, 0)] {
            let (nc, nr) = (c as i32 + dc, r as i32 + dr);
            if nc >= 0
                && nr >= 0
                && (nc as u32) < TRASH_COLS
                && (nr as u32) < TRASH_ROWS
                && !self.wrong_second.contains(&(nc as u32, nr as u32))
            {
                v.push((nc as u32, nr as u32));
            }
        }
        v
    }
    /// Wrong second can: remember it and drop the first switch (it must be found again).
    pub fn report_second_wrong(&mut self, can: (u32, u32)) {
        self.wrong_second.insert(can);
        self.first = None;
    }
}

/// Toggle puzzles (Mauville / Mossdeep): demote switches whose press moved the scene backwards.
#[derive(Debug, Default)]
pub struct ToggleTracker {
    seen: Vec<u64>,
    friction: HashSet<(u32, u32)>,
    presses: HashMap<(u32, u32), u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToggleEffect {
    Changed,
    NoChange,
    /// Landed on a scene hash seen earlier: progress was undone.
    Reverted,
}

impl ToggleTracker {
    pub fn observe(&mut self, cell: (u32, u32), before: u64, after: u64) -> ToggleEffect {
        if !self.seen.contains(&before) {
            self.seen.push(before);
        }
        *self.presses.entry(cell).or_default() += 1;
        let e = if before == after {
            ToggleEffect::NoChange
        } else if self.seen.contains(&after) {
            ToggleEffect::Reverted
        } else {
            ToggleEffect::Changed
        };
        if e != ToggleEffect::Changed {
            self.friction.insert(cell); // FrictionTrap: 1-hop demotion
        }
        if !self.seen.contains(&after) {
            self.seen.push(after);
        }
        e
    }
    pub fn should_press(&self, cell: (u32, u32)) -> bool {
        !self.friction.contains(&cell)
    }
}

/// Sootopolis ice: a tile cracks on the first step and drops you on the second.
#[derive(Debug, Default)]
pub struct IceTiles {
    stepped: HashSet<(u32, u32)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IceStep {
    Ok,
    FallsThrough,
}

impl IceTiles {
    pub fn step_on(&mut self, c: (u32, u32)) -> IceStep {
        if self.stepped.insert(c) {
            IceStep::Ok
        } else {
            IceStep::FallsThrough
        }
    }
    pub fn is_hard_blocked(&self, c: (u32, u32)) -> bool {
        self.stepped.contains(&c)
    }
}

/// Hamiltonian path over open tiles (each exactly once) starting at `start`; small grids only.
pub fn hamiltonian_path(tiles: &HashSet<(u32, u32)>, start: (u32, u32)) -> Option<Vec<(u32, u32)>> {
    if !tiles.contains(&start) || tiles.len() > 30 {
        return None;
    }
    fn dfs(cur: (u32, u32), tiles: &HashSet<(u32, u32)>, seen: &mut Vec<(u32, u32)>) -> bool {
        if seen.len() == tiles.len() {
            return true;
        }
        let (c, r) = cur;
        let mut nb = vec![(c + 1, r), (c, r + 1)];
        if c > 0 {
            nb.push((c - 1, r));
        }
        if r > 0 {
            nb.push((c, r - 1));
        }
        for n in nb {
            if tiles.contains(&n) && !seen.contains(&n) {
                seen.push(n);
                if dfs(n, tiles, seen) {
                    return true;
                }
                seen.pop();
            }
        }
        false
    }
    let mut seen = vec![start];
    dfs(start, tiles, &mut seen).then_some(seen)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stepper_aborts_at_first_failed_condition() {
        let steps = to_micro_steps(&[Button::Down, Button::Down, Button::A], Expect::MustChange);
        let mut n = 0;
        let r = run_macro(&steps, |_| {
            n += 1;
            StepObservation {
                frame_delta: if n == 2 { 0.0 } else { 0.1 },
                surface_ok: true,
            }
        });
        assert_eq!(
            r,
            MacroResult {
                executed: 2,
                aborted: Some(AbortReason::NoChange { at: 1 })
            }
        );
        let r2 = run_macro(&steps, |_| StepObservation {
            frame_delta: 0.1,
            surface_ok: false,
        });
        assert_eq!(r2.aborted, Some(AbortReason::SurfaceChanged { at: 0 }));
        let ok = run_macro(&steps, |_| StepObservation {
            frame_delta: 0.1,
            surface_ok: true,
        });
        assert_eq!(ok.executed, 3);
    }

    #[test]
    fn dpad_pulses_and_pointer_and_cc() {
        assert_eq!(
            dpad_pulses((1, 1), (3, 0)),
            vec![Button::Right, Button::Right, Button::Up]
        );
        assert!(dpad_pulses((2, 2), (2, 2)).is_empty());
        let mut p = PointerTransaction::begin((10.0, 10.0));
        p.move_to((50.0, 60.0));
        assert_eq!(p.cancel(), (10.0, 10.0));
        assert!(p.cancelled);
        assert_ne!(
            normalize_cc(CcKind::App, "FIGHT"),
            normalize_cc(CcKind::Web, "FIGHT")
        );
        let r = Rect::new(0.0, 0.0, 90.0, 90.0);
        assert_eq!(grid_subrect(&r, 1), Rect::new(30.0, 30.0, 30.0, 30.0));
        assert_eq!(grid_subrect(&r, 2).w, 10.0);
    }

    #[test]
    fn bike_macros() {
        assert_eq!(required_bike(ObstacleKind::MachSlope), Some(Bike::Mach));
        assert_eq!(required_bike(ObstacleKind::AcroRail), Some(Bike::Acro));
        assert_eq!(required_bike(ObstacleKind::CutTree), None);
        assert_eq!(mach_sprint(Button::Right, 4).len(), 4);
        assert!(
            mach_sprint(Button::Right, 4)
                .iter()
                .all(|s| *s == BikeStep::Press(Button::Right)),
            "no pause on mach slopes"
        );
        assert!(matches!(acro_bunny_hop(Button::Up)[1], BikeStep::HoldB { ms } if ms >= 2000));
        assert_eq!(
            acro_sideways_hop(Button::Up)[1],
            BikeStep::TapWith {
                a: Button::B,
                b: Button::Up
            }
        );
    }

    #[test]
    fn vermilion_trash_search_order_and_reset() {
        let mut t = VermilionTrash::default();
        assert_eq!(VermilionTrash::even_cans().len(), 8);
        assert_eq!(t.next_first_candidate(), Some((0, 0)), "top-left first");
        t.report_first((0, 0), false);
        assert_eq!(t.next_first_candidate(), Some((2, 0)));
        t.report_first((2, 0), true);
        assert_eq!(t.first, Some((2, 0)));
        assert_eq!(t.second_candidates().len(), 3, "row 0: no up neighbour");
        t.report_second_wrong((2, 1));
        assert_eq!(t.first, None, "wrong second resets the first");
        t.report_first((2, 0), true);
        assert!(!t.second_candidates().contains(&(2, 1)));
    }

    #[test]
    fn toggle_tracker_demotes_reverting_switches() {
        let mut t = ToggleTracker::default();
        assert_eq!(t.observe((1, 1), 10, 20), ToggleEffect::Changed);
        assert!(t.should_press((1, 1)));
        assert_eq!(t.observe((2, 1), 20, 10), ToggleEffect::Reverted);
        assert!(!t.should_press((2, 1)));
        assert_eq!(t.observe((3, 1), 10, 10), ToggleEffect::NoChange);
        assert!(!t.should_press((3, 1)));
    }

    #[test]
    fn ice_tiles_and_hamiltonian_path() {
        let mut ice = IceTiles::default();
        assert_eq!(ice.step_on((1, 1)), IceStep::Ok);
        assert!(ice.is_hard_blocked((1, 1)));
        assert_eq!(ice.step_on((1, 1)), IceStep::FallsThrough);
        // 2x3 block has a Hamiltonian path
        let tiles: HashSet<(u32, u32)> = (0..3).flat_map(|c| (0..2).map(move |r| (c, r))).collect();
        let p = hamiltonian_path(&tiles, (0, 0)).unwrap();
        assert_eq!(p.len(), 6);
        let uniq: HashSet<_> = p.iter().collect();
        assert_eq!(uniq.len(), 6);
        // disconnected tiles have none
        let split: HashSet<(u32, u32)> = [(0, 0), (5, 5)].into_iter().collect();
        assert!(hamiltonian_path(&split, (0, 0)).is_none());
    }
}
