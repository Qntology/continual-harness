//! `pp-bench`: runs POKE-G1..G6 gate suites and writes `gate-report/1` JSON.

use anyhow::Result;
use clap::Parser;
use pp_bench::{run_suite, write_reports, BenchCtx};
use pp_shard::enforce_split_seed_guard;
use pp_types::{SplitKind, UI_NN_DIAG_SEED, UI_NN_HOLDOUT_SEED};
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(name = "pp-bench", about = "Raon-PokePilot gate suites")]
struct Args {
    #[arg(long, default_value = "all")]
    suite: String,
    /// diag | holdout
    #[arg(long, default_value = "diag")]
    split: String,
    #[arg(long)]
    seed: Option<u64>,
    #[arg(long)]
    release_seal: bool,
    #[arg(long)]
    parity_dir: Option<PathBuf>,
    #[arg(long)]
    head_weights: Option<PathBuf>,
    #[arg(long)]
    dense_weights: Option<PathBuf>,
    #[arg(long)]
    output: Option<PathBuf>,
}

fn run() -> Result<i32> {
    let a = Args::parse();
    let split = match a.split.as_str() {
        "diag" => SplitKind::Diag,
        "holdout" => SplitKind::Holdout,
        o => anyhow::bail!("unknown split '{o}' (diag|holdout)"),
    };
    let seed = a.seed.unwrap_or(if split == SplitKind::Holdout {
        UI_NN_HOLDOUT_SEED
    } else {
        UI_NN_DIAG_SEED
    });
    // Rule 7 guard BEFORE any suite executes.
    enforce_split_seed_guard(split, seed, a.release_seal)?;
    let mut ctx = BenchCtx::from_manifest_dir(split, seed, a.release_seal);
    ctx.parity_dir = a.parity_dir;
    ctx.head_weights = a.head_weights;
    ctx.dense_weights = a.dense_weights;
    let reports = run_suite(&a.suite, &ctx)?;
    for r in &reports {
        println!(
            "{} {:<34} {}",
            r.gate,
            r.scenario,
            if r.passed { "PASS" } else { "FAIL" }
        );
        if !r.passed {
            for n in r.notes.iter().take(6) {
                println!("    note: {n}");
            }
        }
    }
    if let Some(out) = &a.output {
        write_reports(out, &reports)?;
        println!("report: {}", out.display());
    }
    Ok(if reports.iter().all(|r| r.passed) {
        0
    } else {
        1
    })
}

fn main() {
    match run() {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            eprintln!("error: {e:#}");
            std::process::exit(2);
        }
    }
}
