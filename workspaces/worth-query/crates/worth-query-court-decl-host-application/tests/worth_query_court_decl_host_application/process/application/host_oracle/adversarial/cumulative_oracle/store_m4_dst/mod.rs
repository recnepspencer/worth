//! Store M4.6b: Composed Seeded DST Suite (`S1`–`S10`), Production-Observed
//! NDJSON Trace Validation (`StoreM4ScaleReclaimTrace.tla`), Named Negative
//! Mutant Kills (`M1`–`M10`), Independent 4-Axis `10x` Scaling + Verus Mutant
//! Kill, and Release-Graph `trybuild` Compile-Fail Fences against Real Crates.
mod fences;
mod mutants_1_5;
mod mutants_6_10;
mod mutants_rel;
mod phys_ops;
mod s10_scale;
mod s1_evict;
mod s2_hub_helpers;
mod s2_placement;
mod s3_budget;
mod s4_branches;
mod s5_cursors;
mod s5_cursors_dir;
mod s6_reclaim;
mod s7_extent_crash;
mod s8_generation;
mod s9_concurrent;
mod trace_io;
mod trace_project;
mod trace_w1;
mod trace_w2;
mod trace_w34;
mod trace_w4;
mod trace_w5;
mod verus_mutants;

use super::super::media_fault_sweep::panic_message;
use super::SplitMix64;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

const DEFAULT_M4_DST_SEED_COUNT: u64 = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BackendKind {
    Memory,
    Directory,
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct M4DstStats {
    pub s1_runs: usize,
    pub s2_runs: usize,
    pub s3_runs: usize,
    pub s4_runs: usize,
    pub s5_runs: usize,
    pub s6_runs: usize,
    pub s7_runs: usize,
    pub s8_runs: usize,
    pub s9_runs: usize,
    pub s10_runs: usize,
    pub memory_runs: usize,
    pub directory_runs: usize,
}

impl M4DstStats {
    fn merge(&mut self, other: Self) {
        self.s1_runs += other.s1_runs;
        self.s2_runs += other.s2_runs;
        self.s3_runs += other.s3_runs;
        self.s4_runs += other.s4_runs;
        self.s5_runs += other.s5_runs;
        self.s6_runs += other.s6_runs;
        self.s7_runs += other.s7_runs;
        self.s8_runs += other.s8_runs;
        self.s9_runs += other.s9_runs;
        self.s10_runs += other.s10_runs;
        self.memory_runs += other.memory_runs;
        self.directory_runs += other.directory_runs;
    }
}

pub(super) fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(4)
        .expect("repo root 4 levels above worth-query-court-decl-host-application")
        .to_path_buf()
}

pub(super) fn parse_m4_dst_seeds() -> Vec<u64> {
    let Ok(raw) = std::env::var("WORTH_M4_DST_SEEDS") else {
        return (0..DEFAULT_M4_DST_SEED_COUNT).collect();
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return (0..DEFAULT_M4_DST_SEED_COUNT).collect();
    }
    if let Some((a, b)) = trimmed.split_once("..=") {
        let start: u64 = a.trim().parse().expect("valid start seed");
        let end: u64 = b.trim().parse().expect("valid inclusive end seed");
        assert!(start <= end, "empty seed range {trimmed}");
        return (start..=end).collect();
    }
    if let Some((a, b)) = trimmed.split_once("..") {
        let start: u64 = a.trim().parse().expect("valid start seed");
        let end: u64 = b.trim().parse().expect("valid end seed");
        assert!(start < end, "empty seed range {trimmed}");
        return (start..end).collect();
    }
    if trimmed.contains(',') {
        let seeds: Vec<u64> = trimmed
            .split(',')
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.trim().parse().expect("valid comma-separated seed"))
            .collect();
        assert!(!seeds.is_empty(), "WORTH_M4_DST_SEEDS must not be empty");
        return seeds;
    }
    let count: u64 = trimmed
        .parse()
        .expect("WORTH_M4_DST_SEEDS must be count, start..end, start..=end, or CSV");
    assert!(count > 0, "WORTH_M4_DST_SEEDS count must be > 0");
    (0..count).collect()
}

pub(super) fn m4_trace_dir() -> Option<PathBuf> {
    std::env::var_os("WORTH_M4_DST_TRACE_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn execute_seeded_scenario(
    scenario: usize,
    backend: BackendKind,
    seed: u64,
    stats: &mut M4DstStats,
) {
    match scenario {
        0 => {
            s1_evict::run_s1_eviction_and_rewarm(backend, seed);
            stats.s1_runs += 1;
        }
        1 => {
            s2_placement::run_s2_single_group_fanout_and_paged_reopen(backend, seed);
            stats.s2_runs += 1;
        }
        2 => {
            s3_budget::run_s3_exhaustion_and_cancellation(backend, seed);
            stats.s3_runs += 1;
        }
        3 => {
            s4_branches::run_s4_home_fork_pins_and_branch_lifecycle(backend, seed);
            stats.s4_runs += 1;
        }
        4 => {
            s5_cursors::run_s5_historical_cursors_and_index_discard(backend, seed);
            stats.s5_runs += 1;
        }
        5 => {
            s6_reclaim::run_s6_safe_reclamation_and_space_return(backend, seed);
            stats.s6_runs += 1;
        }
        6 => {
            s7_extent_crash::run_s7_chained_crash_reclamation_and_reuse(backend, seed);
            stats.s7_runs += 1;
        }
        7 => {
            s8_generation::run_s8_writeback_fence_and_candidate_cancel(backend, seed);
            stats.s8_runs += 1;
        }
        8 => {
            s9_concurrent::run_s9_concurrent_prep_and_archive_race(backend, seed);
            stats.s9_runs += 1;
        }
        9 => {
            s10_scale::run_s10_lightweight_headroom_probe(backend, seed);
            stats.s10_runs += 1;
        }
        _ => unreachable!(),
    }
}

fn run_seeded_scenario_step(seed: u64, trace_out: Option<&std::path::Path>) -> M4DstStats {
    let mut rng = SplitMix64::new(seed ^ 0x4D34_3642_D570_0001);
    let mut stats = M4DstStats::default();
    let backend = if (seed & 1) == 0 {
        BackendKind::Memory
    } else {
        BackendKind::Directory
    };
    match backend {
        BackendKind::Memory => stats.memory_runs += 1,
        BackendKind::Directory => stats.directory_runs += 1,
    }
    let tag = match backend {
        BackendKind::Memory => "mem",
        BackendKind::Directory => "dir",
    };
    // Always execute the ACTUAL seeded S1–S10 scenarios on the selected backend
    // (NEVER substituting witnesses when trace export is active!). Scope each
    // scenario in its own `BarrierTraceScope` so two independent store instances
    // never mix extent identities or allocation generations in one trace.
    let primary = (seed as usize / 2) % 10;
    let secondary = rng.range(10);
    for (idx, scenario) in [primary, secondary].into_iter().enumerate() {
        let trace_scope = trace_out
            .map(|_| worth_store::physical_runtime::certification::BarrierTraceScope::begin());
        execute_seeded_scenario(scenario, backend, seed, &mut stats);
        if let (Some(dir), Some(scope)) = (trace_out, trace_scope) {
            let evs = scope.drain_events();
            drop(scope);
            let label = format!("seed-{seed:03}-{tag}-s{}", scenario + 1);
            let projected =
                trace_io::project_seeded_barriers_to_tlc_trace(&evs).unwrap_or_else(|| {
                    panic!("{label}: seeded run emitted no projectable barriers: {evs:?}")
                });
            if idx == 0 {
                let path = dir.join(format!("{label}.ndjson"));
                projected.write_ndjson(&path);
                if trace_io::tlc_is_required() {
                    trace_io::run_tlc_trace_check(&path, 0, &label);
                }
            }
        }
    }
    stats
}

fn run_m4_dst_parallel(seeds: &[u64], trace_out: Option<&PathBuf>) {
    if let Some(dir) = trace_out {
        std::fs::create_dir_all(dir)
            .unwrap_or_else(|e| panic!("create WORTH_M4_DST_TRACE_DIR {dir:?}: {e}"));
    }
    let max_workers = if trace_out.is_some() && trace_io::tlc_is_required() {
        8
    } else {
        16
    };
    let workers = std::thread::available_parallelism()
        .map(usize::from)
        .unwrap_or(4)
        .clamp(1, max_workers)
        .min(seeds.len().max(1));
    let next = AtomicUsize::new(0);
    let aborted = Arc::new(AtomicBool::new(false));
    let errors = Mutex::new(Vec::<String>::new());
    let stats = Mutex::new(M4DstStats::default());
    let started = Instant::now();

    std::thread::scope(|scope| {
        for _ in 0..workers {
            let (next, errors, stats) = (&next, &errors, &stats);
            let aborted = Arc::clone(&aborted);
            scope.spawn(move || loop {
                if aborted.load(Ordering::Acquire) {
                    break;
                }
                let idx = next.fetch_add(1, Ordering::Relaxed);
                if idx >= seeds.len() {
                    break;
                }
                let seed = seeds[idx];
                let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    run_seeded_scenario_step(seed, trace_out.map(PathBuf::as_path))
                }));
                match res {
                    Ok(seed_stats) => stats.lock().unwrap().merge(seed_stats),
                    Err(payload) => {
                        aborted.store(true, Ordering::Release);
                        errors
                            .lock()
                            .unwrap()
                            .push(format!("seed={seed}: {}", panic_message(&*payload)));
                    }
                }
            });
        }
    });

    let elapsed = started.elapsed();
    let errs = errors.into_inner().unwrap();
    assert!(
        errs.is_empty(),
        "Store M4 DST failures (re-run with WORTH_M4_DST_SEEDS=<seed>):\n{}",
        errs.join("\n")
    );
    let totals = stats.into_inner().unwrap();
    if seeds.len() >= 20 {
        assert!(
            totals.s1_runs > 0
                && totals.s2_runs > 0
                && totals.s3_runs > 0
                && totals.s4_runs > 0
                && totals.s5_runs > 0
                && totals.s6_runs > 0
                && totals.s7_runs > 0
                && totals.s8_runs > 0
                && totals.s9_runs > 0
                && totals.s10_runs > 0
                && totals.memory_runs > 0
                && totals.directory_runs > 0,
            "Store M4 DST sweep missed expected scenario/backend coverage: {totals:?}"
        );
    }
    let secs = elapsed.as_secs_f64().max(1e-6);
    eprintln!(
        "[M4-DST] passed {} seeds (stats={:?}) in {:.2}s ({:.1} seeds/s, workers={})",
        seeds.len(),
        totals,
        secs,
        (seeds.len() as f64) / secs,
        workers
    );
}

#[test]
fn store_m4_dst_seeded_suite_all_scenarios() {
    let seeds = parse_m4_dst_seeds();
    let trace_out = m4_trace_dir();
    run_m4_dst_parallel(&seeds, trace_out.as_ref());
}

#[test]
fn store_m4_dst_scenarios_memory_and_directory_matrix() {
    for backend in [BackendKind::Memory, BackendKind::Directory] {
        s1_evict::run_s1_eviction_and_rewarm(backend, 11);
        s2_placement::run_s2_single_group_fanout_and_paged_reopen(backend, 22);
        s3_budget::run_s3_exhaustion_and_cancellation(backend, 33);
        s4_branches::run_s4_home_fork_pins_and_branch_lifecycle(backend, 44);
        s5_cursors::run_s5_historical_cursors_and_index_discard(backend, 55);
        s6_reclaim::run_s6_safe_reclamation_and_space_return(backend, 66);
        s7_extent_crash::run_s7_chained_crash_reclamation_and_reuse(backend, 77);
        s8_generation::run_s8_writeback_fence_and_candidate_cancel(backend, 88);
        s9_concurrent::run_s9_concurrent_prep_and_archive_race(backend, 99);
        s10_scale::run_s10_lightweight_headroom_probe(backend, 110);
    }
}

#[test]
fn store_m4_dst_observed_production_traces_validate_in_tlc() {
    trace_w4::run_all_production_traces_and_validate_in_tlc();
}

#[test]
fn store_m4_dst_all_ten_mutants_killed_individually() {
    mutants_1_5::verify_mutants_m1_through_m5();
    mutants_6_10::verify_mutants_m6_through_m10();
}

#[test]
fn store_m4_dst_external_crate_compile_fail_fences() {
    fences::verify_all_four_external_crate_fence_families();
}

#[test]
fn store_m4_dst_multi_axis_ten_x_scaling_and_verus_mutant_kill() {
    s10_scale::run_s10_full_multi_axis_scaling_and_verus_kill();
}
