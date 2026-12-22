//! ReflexCompiler: promote operation sequences to deterministic templates after `min_accepts` verified runs.

use pp_types::{Button, Polarity, ScreenKind};
use std::collections::{HashMap, HashSet};

pub const MIN_ACCEPTS: u32 = 2;

/// Template identity. There is deliberately no raw coordinate field.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ReflexKey {
    pub screen: ScreenKind,
    pub prototype_key_hash: u64,
    pub layout_variant: u8,
    pub polarity: Polarity,
    pub semantic_target: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReflexTemplate {
    pub key: ReflexKey,
    pub buttons: Vec<Button>,
    pub accepts: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReflexRun {
    Ok(Vec<Button>),
    /// Surface signature changed mid-run: abort and record friction.
    Aborted,
    NoTemplate,
}

#[derive(Debug, Default)]
pub struct ReflexCompiler {
    pending: HashMap<(ReflexKey, Vec<Button>), u32>,
    templates: HashMap<ReflexKey, ReflexTemplate>,
    pub friction_traps: HashSet<ReflexKey>,
}

impl ReflexCompiler {
    pub fn new() -> Self {
        Self::default()
    }

    /// Record one execution outcome. Only post-verified, friction-free runs count toward promotion.
    pub fn observe(
        &mut self,
        key: &ReflexKey,
        buttons: &[Button],
        verified: bool,
        friction_free: bool,
    ) -> Option<&ReflexTemplate> {
        if !verified || !friction_free {
            self.pending.remove(&(key.clone(), buttons.to_vec()));
            if !friction_free {
                self.friction_traps.insert(key.clone());
                self.templates.remove(key);
            }
            return None;
        }
        if self.friction_traps.contains(key) {
            return None;
        }
        let n = self
            .pending
            .entry((key.clone(), buttons.to_vec()))
            .or_insert(0);
        *n += 1;
        if *n >= MIN_ACCEPTS {
            let accepts = *n;
            self.templates.insert(
                key.clone(),
                ReflexTemplate {
                    key: key.clone(),
                    buttons: buttons.to_vec(),
                    accepts,
                },
            );
        }
        self.templates.get(key)
    }

    pub fn lookup(&self, key: &ReflexKey) -> Option<&ReflexTemplate> {
        self.templates.get(key)
    }

    /// Execute-time check: stop immediately if the surface drifted from the one recorded.
    pub fn run(&mut self, key: &ReflexKey, expected_sig: u64, current_sig: u64) -> ReflexRun {
        let Some(t) = self.templates.get(key) else {
            return ReflexRun::NoTemplate;
        };
        if expected_sig != current_sig {
            let k = t.key.clone();
            self.friction_traps.insert(k.clone());
            self.templates.remove(&k);
            return ReflexRun::Aborted;
        }
        ReflexRun::Ok(t.buttons.clone())
    }

    pub fn template_count(&self) -> usize {
        self.templates.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(layout: u8) -> ReflexKey {
        ReflexKey {
            screen: ScreenKind::BagScroll,
            prototype_key_hash: 9,
            layout_variant: layout,
            polarity: Polarity::Move,
            semantic_target: "POTION".into(),
        }
    }
    const SEQ: [Button; 3] = [Button::Start, Button::Down, Button::A];

    #[test]
    fn promoted_only_after_two_verified_friction_free_runs() {
        let mut c = ReflexCompiler::new();
        assert!(c.observe(&key(0), &SEQ, true, true).is_none());
        assert!(c.lookup(&key(0)).is_none());
        let t = c.observe(&key(0), &SEQ, true, true).unwrap();
        assert_eq!(t.accepts, 2);
        assert!(c.lookup(&key(0)).is_some());
    }

    #[test]
    fn unverified_runs_do_not_count_and_layouts_do_not_share() {
        let mut c = ReflexCompiler::new();
        c.observe(&key(0), &SEQ, false, true);
        c.observe(&key(0), &SEQ, true, true);
        assert!(c.lookup(&key(0)).is_none());
        c.observe(&key(1), &SEQ, true, true);
        c.observe(&key(1), &SEQ, true, true);
        assert!(c.lookup(&key(1)).is_some());
        assert!(
            c.lookup(&key(0)).is_none(),
            "different layout variant is a different template"
        );
    }

    #[test]
    fn surface_drift_aborts_and_records_friction() {
        let mut c = ReflexCompiler::new();
        c.observe(&key(0), &SEQ, true, true);
        c.observe(&key(0), &SEQ, true, true);
        assert_eq!(c.run(&key(0), 5, 5), ReflexRun::Ok(SEQ.to_vec()));
        assert_eq!(c.run(&key(0), 5, 6), ReflexRun::Aborted);
        assert!(c.friction_traps.contains(&key(0)));
        assert_eq!(c.run(&key(0), 5, 5), ReflexRun::NoTemplate);
        // a trapped key can no longer be promoted
        c.observe(&key(0), &SEQ, true, true);
        c.observe(&key(0), &SEQ, true, true);
        assert!(c.lookup(&key(0)).is_none());
    }

    #[test]
    fn friction_run_demotes_existing_template() {
        let mut c = ReflexCompiler::new();
        c.observe(&key(0), &SEQ, true, true);
        c.observe(&key(0), &SEQ, true, true);
        assert_eq!(c.template_count(), 1);
        c.observe(&key(0), &SEQ, true, false);
        assert_eq!(c.template_count(), 0);
    }
}
