//! Per-operation samples of one workload and the JSON report the parity driver
//! reads: nearest-rank percentiles, summed media cost, and allocation means.
use std::time::Duration;
use worth_query_testkit_host::facade::host::commit_cost::{AllocDelta, MediaCost};

/// One measured operation.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Sample {
    pub(crate) elapsed: Duration,
    pub(crate) media: Option<MediaCost>,
    pub(crate) allocations: AllocDelta,
}

/// Run identity echoed into every report.
#[derive(Debug, Clone)]
pub(crate) struct RunIdentity {
    pub(crate) workload: &'static str,
    pub(crate) initial_rows: u64,
    pub(crate) prior_checkpoints: u64,
    pub(crate) durability: &'static str,
    pub(crate) profile: &'static str,
}

fn nearest_rank(sorted: &[u64], percent: u64) -> u64 {
    let rank = (sorted.len() as u64 * percent).div_ceil(100).max(1);
    sorted[rank as usize - 1]
}

/// The report of one workload run; `phases` carries named sub-timings.
pub(crate) fn report(
    identity: &RunIdentity,
    samples: &[Sample],
    final_checksum: u64,
    phases: serde_json::Value,
) -> serde_json::Value {
    assert!(!samples.is_empty(), "a workload measures at least one op");
    let mut micros: Vec<u64> = samples
        .iter()
        .map(|sample| sample.elapsed.as_micros() as u64)
        .collect();
    micros.sort_unstable();
    let ops = samples.len() as u64;
    let media = samples.iter().map(|sample| sample.media).try_fold(
        MediaCost::default(),
        |mut total, media| {
            total += media?;
            Some(total)
        },
    );
    let alloc_count: u64 = samples.iter().map(|s| s.allocations.alloc_count).sum();
    let alloc_bytes: u64 = samples.iter().map(|s| s.allocations.alloc_bytes).sum();
    let media_field = |pick: fn(&MediaCost) -> u64| media.as_ref().map(pick);
    serde_json::json!({
        "engine": "worth",
        "workload": identity.workload,
        "initial_rows": identity.initial_rows,
        "prior_checkpoints": identity.prior_checkpoints,
        "durability": identity.durability,
        "profile": identity.profile,
        "measured_ops": ops,
        "p50_us": nearest_rank(&micros, 50),
        "p95_us": nearest_rank(&micros, 95),
        "p99_us": nearest_rank(&micros, 99),
        "max_us": micros[micros.len() - 1],
        "mean_us": micros.iter().sum::<u64>() / ops,
        "total_full_syncs": media_field(|m| m.full_syncs),
        "total_barrier_syncs": media_field(|m| m.barrier_syncs),
        "total_directory_syncs": media_field(|m| m.directory_syncs),
        "total_files_created": media_field(|m| m.files_created),
        "total_replacements": media_field(|m| m.replacements),
        "total_writes": media_field(|m| m.writes),
        "alloc_count_per_op": alloc_count / ops,
        "alloc_bytes_per_op": alloc_bytes / ops,
        "alloc_scope": "measuring thread",
        "final_checksum": format!("{final_checksum:016x}"),
        "phases_us": phases,
        "media_shapes": media_shapes(samples),
    })
}

/// Measured ops grouped by their exact media cost, so plain one-WAL-member
/// commits stay distinguishable from commits that also ran maintenance.
fn media_shapes(samples: &[Sample]) -> Vec<serde_json::Value> {
    let mut shapes: std::collections::BTreeMap<_, Vec<u64>> = Default::default();
    for sample in samples {
        let Some(m) = sample.media else { continue };
        let shape = (
            m.writes,
            m.full_syncs,
            m.barrier_syncs,
            m.directory_syncs,
            m.files_created,
            m.replacements,
        );
        shapes
            .entry(shape)
            .or_default()
            .push(sample.elapsed.as_micros() as u64);
    }
    shapes
        .into_iter()
        .map(|((writes, full, barrier, directory, created, replaced), mut micros)| {
            micros.sort_unstable();
            serde_json::json!({
                "writes": writes, "full_syncs": full, "barrier_syncs": barrier,
                "directory_syncs": directory, "files_created": created, "replacements": replaced,
                "ops": micros.len(), "p50_us": nearest_rank(&micros, 50),
                "max_us": micros[micros.len() - 1],
            })
        })
        .collect()
}
