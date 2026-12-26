//! Where a run spends its time: total and count per named span.
//!
//! The game goes on while the pilot thinks, so a slow request is not only lost time.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::Instant;

static TOTALS: Mutex<BTreeMap<String, (u64, f64)>> = Mutex::new(BTreeMap::new());

/// Counts the time until it is dropped.
pub struct Span {
    name: String,
    started: Instant,
}

pub fn span(name: &str) -> Span {
    Span {
        name: name.to_string(),
        started: Instant::now(),
    }
}

impl Drop for Span {
    fn drop(&mut self) {
        if let Ok(mut totals) = TOTALS.lock() {
            let entry = totals.entry(std::mem::take(&mut self.name)).or_default();
            entry.0 += 1;
            entry.1 += self.started.elapsed().as_secs_f64();
        }
    }
}

/// `name=seconds/count` for every span, the longest first.
pub fn summary() -> String {
    let Ok(totals) = TOTALS.lock() else {
        return String::new();
    };
    let mut rows: Vec<_> = totals.iter().collect();
    rows.sort_by(|a, b| b.1 .1.total_cmp(&a.1 .1));
    let cells: Vec<String> = rows
        .iter()
        .map(|(name, (n, s))| format!("{name}={s:.1}s/{n}"))
        .collect();
    cells.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spans_add_up_by_name() {
        for _ in 0..3 {
            let _s = span("perf-test");
        }
        assert!(summary().contains("perf-test=0.0s/3"));
    }
}
