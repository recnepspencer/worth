//! Replays the actual Directory Home's seeded observations through Quint.
use crate::causal_merge_dx;
use serde_json::json;
use std::path::PathBuf;
use worth_dst::{DstRunner, Seed, Spec};

const SHARDS: usize = 4;

#[test]
fn real_custody_journeys_shard_0() {
    run_custody_seeds(0);
}

#[test]
fn real_custody_journeys_shard_1() {
    run_custody_seeds(1);
}

#[test]
fn real_custody_journeys_shard_2() {
    run_custody_seeds(2);
}

#[test]
fn real_custody_journeys_shard_3() {
    run_custody_seeds(3);
}

fn run_custody_seeds(shard: u64) {
    let trace_dir = std::env::var_os("WORTH_DST_TRACE_DIR").map(PathBuf::from);
    let seeds = std::env::var("WORTH_DST_SEEDS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(256);
    for seed in (shard..seeds).step_by(SHARDS) {
        let spec = Spec::new(Seed::new(seed), 0, 1);
        let path = causal_merge_dx::temp_home("seeded-custody");
        DstRunner::run(&spec, |_, runner| {
            let width = runner.rng().pick(&[4, 6, 9, 12]);
            let probes = if seed % 33 == 0 { 160 } else { 0 };
            let close_before_crash = runner.rng().pick(&[false, true]);
            let trace =
                causal_merge_dx::custody_journey::journey(&path, width, probes, close_before_crash);
            if let Some(dir) = &trace_dir {
                std::fs::create_dir_all(dir)?;
                std::fs::write(
                    dir.join(format!("obligation-custody-{seed}.itf.json")),
                    serde_json::to_vec(&json!({
                        "#meta": { "format": "ITF" },
                        "vars": ["took", "fenced", "closed", "retained", "staged"],
                        "states": trace,
                    }))?,
                )?;
            }
            std::fs::remove_dir_all(&path)
        })
        .unwrap_or_else(|cause| panic!("custody seed {seed}: {cause:?}"));
    }
}

#[path = "feature_refresh.rs"]
mod feature_refresh;

#[path = "review_resolution/mod.rs"]
mod review_resolution;

#[path = "signal_overlay.rs"]
mod signal_overlay;
