//! JSONL trace recording and offline replay (no network, no emulator).

use anyhow::{Context, Result};
use pp_types::TraceRecord;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::Path;

pub struct TraceRecorder {
    w: BufWriter<File>,
    pub count: u64,
}

impl TraceRecorder {
    pub fn create(path: &Path) -> Result<Self> {
        if let Some(p) = path.parent() {
            fs::create_dir_all(p)?;
        }
        Ok(TraceRecorder {
            w: BufWriter::new(File::create(path)?),
            count: 0,
        })
    }
    pub fn record(&mut self, r: &TraceRecord) -> Result<()> {
        serde_json::to_writer(&mut self.w, r)?;
        self.w.write_all(b"\n")?;
        self.count += 1;
        Ok(())
    }
    pub fn finish(mut self) -> Result<u64> {
        self.w.flush()?;
        Ok(self.count)
    }
}

pub fn read_trace(path: &Path) -> Result<Vec<TraceRecord>> {
    let f = BufReader::new(File::open(path).with_context(|| format!("open {}", path.display()))?);
    let mut out = vec![];
    for (i, line) in f.lines().enumerate() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        out.push(serde_json::from_str(&line).with_context(|| format!("trace line {}", i + 1))?);
    }
    Ok(out)
}

/// Replays records through a deterministic decision closure and returns indices where it disagrees
/// with the recorded `selected_plan` label (empty = identical decisions).
pub fn replay_decisions<F: FnMut(&TraceRecord) -> Option<String>>(
    records: &[TraceRecord],
    mut decide: F,
) -> Vec<usize> {
    let mut diffs = vec![];
    for (i, r) in records.iter().enumerate() {
        let recorded = r
            .selected_plan
            .as_ref()
            .and_then(|p| p.get("label"))
            .and_then(|l| l.as_str())
            .map(|s| s.to_string());
        if decide(r) != recorded {
            diffs.push(i);
        }
    }
    diffs
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn roundtrip_and_replay() {
        let p = std::env::temp_dir().join("pp_trace_test").join("t.jsonl");
        let mut rec = TraceRecorder::create(&p).unwrap();
        for i in 0..3u64 {
            let r = TraceRecord {
                frame_seq: i,
                selected_plan: Some(json!({"label": format!("L{i}")})),
                ..Default::default()
            };
            rec.record(&r).unwrap();
        }
        assert_eq!(rec.finish().unwrap(), 3);
        let recs = read_trace(&p).unwrap();
        assert_eq!(recs.len(), 3);
        assert!(replay_decisions(&recs, |r| Some(format!("L{}", r.frame_seq))).is_empty());
        assert_eq!(replay_decisions(&recs, |_| Some("X".into())), vec![0, 1, 2]);
    }
}
