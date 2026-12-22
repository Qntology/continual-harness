//! VRAM budgeting (CostBook / DeviceBudget), StagePinnedLock residual, flush and copy policies.

pub const TARGET_SAFETY_MARGIN_MB: f64 = 1536.0;
pub const STAGE_PINNED_RESIDUAL_MAX_MB: f64 = 32.0;
pub const SYNC_COPY_MAX_BYTES: u64 = 4 * 1024 * 1024;
pub const FLUSH_MIN_MS: u64 = 150;
pub const FLUSH_MAX_MS: u64 = 250;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DeviceBudget {
    pub driver_free_mb: f64,
    pub os_budget_free_mb: f64,
    pub pool_idle_mb: f64,
}

impl DeviceBudget {
    /// `min(driver_free, os_budget_free) + pool_idle`.
    pub fn available_mb(&self) -> f64 {
        self.driver_free_mb.min(self.os_budget_free_mb) + self.pool_idle_mb
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CostBook {
    pub vision_mb: f64,
    pub raon_mb: f64,
    pub nms_mb: f64,
    pub activation_mb: f64,
}

impl CostBook {
    /// Midpoints of the PRD design ranges (design targets, not measurements).
    pub fn design_midpoint() -> CostBook {
        CostBook {
            vision_mb: (550.0 + 780.0) / 2.0,
            raon_mb: (1350.0 + 1680.0) / 2.0,
            nms_mb: (45.0 + 95.0) / 2.0,
            activation_mb: (250.0 + 450.0) / 2.0,
        }
    }
    pub fn total_mb(&self) -> f64 {
        self.vision_mb + self.raon_mb + self.nms_mb + self.activation_mb
    }
    /// Re-measure a model cost from the VRAM delta around its load.
    pub fn calibrate_from_load(&mut self, which: Model, free_before_mb: f64, free_after_mb: f64) {
        let d = (free_before_mb - free_after_mb).max(0.0);
        match which {
            Model::Vision => self.vision_mb = d,
            Model::Raon => self.raon_mb = d,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Model {
    Vision,
    Raon,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Residency {
    /// Both models resident, zero swaps.
    CoResident,
    /// Tight: split embedding batches to cut the instantaneous activation footprint.
    SplitBatches,
    /// Does not fit even split: caller must pick a smaller backend / CPU.
    Insufficient,
}

pub fn plan_residency(book: &CostBook, budget: &DeviceBudget) -> Residency {
    let avail = budget.available_mb();
    if avail - book.total_mb() >= TARGET_SAFETY_MARGIN_MB {
        Residency::CoResident
    } else if avail - (book.total_mb() - book.activation_mb * 0.5) >= 256.0 {
        Residency::SplitBatches
    } else {
        Residency::Insufficient
    }
}

pub fn stage_pinned_lock_ok(residual_mb: f64) -> bool {
    residual_mb <= STAGE_PINNED_RESIDUAL_MAX_MB
}

pub fn should_flush(moved_bytes: u64, elapsed_ms: u64, flush_bytes: u64) -> bool {
    elapsed_ms >= FLUSH_MIN_MS || moved_bytes >= flush_bytes || elapsed_ms > FLUSH_MAX_MS
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyMode {
    Sync,
    AsyncPinned,
}

pub fn copy_mode(bytes: u64) -> CopyMode {
    if bytes < SYNC_COPY_MAX_BYTES {
        CopyMode::Sync
    } else {
        CopyMode::AsyncPinned
    }
}

/// ACCEL-CHECK: accept the fast kernel only if finite and within relative tolerance of reference.
pub fn accel_check(reference: &[f32], fast: &[f32], rel_tol: f64) -> bool {
    if reference.len() != fast.len() || fast.iter().any(|x| !x.is_finite()) {
        return false;
    }
    let num: f64 = reference
        .iter()
        .zip(fast)
        .map(|(a, b)| ((*a - *b) as f64).powi(2))
        .sum::<f64>()
        .sqrt();
    let den: f64 = reference
        .iter()
        .map(|a| (*a as f64).powi(2))
        .sum::<f64>()
        .sqrt()
        .max(1e-12);
    num / den <= rel_tol
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budget_uses_min_plus_pool() {
        let b = DeviceBudget {
            driver_free_mb: 6000.0,
            os_budget_free_mb: 5000.0,
            pool_idle_mb: 300.0,
        };
        assert_eq!(b.available_mb(), 5300.0);
    }

    #[test]
    fn residency_decisions() {
        let book = CostBook::design_midpoint();
        let roomy = DeviceBudget {
            driver_free_mb: 7600.0,
            os_budget_free_mb: 7600.0,
            pool_idle_mb: 0.0,
        };
        assert_eq!(plan_residency(&book, &roomy), Residency::CoResident);
        let tight = DeviceBudget {
            driver_free_mb: 3000.0,
            os_budget_free_mb: 3000.0,
            pool_idle_mb: 0.0,
        };
        assert_eq!(plan_residency(&book, &tight), Residency::SplitBatches);
        let none = DeviceBudget {
            driver_free_mb: 1500.0,
            os_budget_free_mb: 1500.0,
            pool_idle_mb: 0.0,
        };
        assert_eq!(plan_residency(&book, &none), Residency::Insufficient);
    }

    #[test]
    fn calibrate_pinned_flush_copy_and_accel() {
        let mut b = CostBook::design_midpoint();
        b.calibrate_from_load(Model::Raon, 6000.0, 4400.0);
        assert_eq!(b.raon_mb, 1600.0);
        assert!(stage_pinned_lock_ok(32.0) && !stage_pinned_lock_ok(32.5));
        assert!(
            should_flush(0, 160, u64::MAX)
                && !should_flush(10, 50, 100)
                && should_flush(200, 10, 100)
        );
        assert_eq!(copy_mode(1024), CopyMode::Sync);
        assert_eq!(copy_mode(8 * 1024 * 1024), CopyMode::AsyncPinned);
        assert!(accel_check(&[1.0, 2.0], &[1.0, 2.0001], 1e-3));
        assert!(!accel_check(&[1.0, 2.0], &[1.0, f32::NAN], 1e-3));
        assert!(!accel_check(&[1.0, 2.0], &[1.5, 2.0], 1e-3));
    }
}
