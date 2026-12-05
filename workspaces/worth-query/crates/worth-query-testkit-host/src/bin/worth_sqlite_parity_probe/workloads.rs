//! The parity workloads on the WORTH Directory Home. Every workload mirrors the
//! driver's SQLite statement sequence exactly: commit `j` (counted from one
//! across the Home's life) sets row 1's balance to `1_000_000 + j`, and point
//! read `i` selects row `(i * 7919) % rows + 1`.
use crate::latency_report::{report, RunIdentity, Sample};
use crate::parity_home::{self, Home};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryRequestScope,
    storage::{MediaCounterObserver, StoreCommitDurability},
};
use worth_query_testkit_host::facade::host::checkpoint_capture;
use worth_query_testkit_host::facade::host::commit_cost::{measure_allocations, MediaCost};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ParityDurability {
    /// `StrictFullSync`, paired with SQLite `synchronous = FULL`.
    Full,
    /// `BarrierSync`, paired with SQLite `synchronous = FULL`.
    Barrier,
    /// `CheckpointSync`, paired with SQLite `synchronous = NORMAL`.
    Normal,
}

impl ParityDurability {
    pub(crate) fn parse(name: &str) -> Option<Self> {
        match name {
            "full" => Some(Self::Full),
            "barrier" => Some(Self::Barrier),
            "normal" => Some(Self::Normal),
            _ => None,
        }
    }

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Barrier => "barrier",
            Self::Normal => "normal",
        }
    }

    fn store(self, normal_interval: std::num::NonZeroU64) -> StoreCommitDurability {
        match self {
            Self::Full => StoreCommitDurability::StrictFullSync,
            Self::Barrier => StoreCommitDurability::BarrierSync,
            Self::Normal => StoreCommitDurability::CheckpointSync {
                interval: normal_interval,
            },
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Scenario {
    pub(crate) workload: &'static str,
    pub(crate) rows: u64,
    pub(crate) prior_checkpoints: u64,
    pub(crate) durability: ParityDurability,
    pub(crate) normal_interval: std::num::NonZeroU64,
    pub(crate) warmup: u64,
    pub(crate) measured: u64,
    pub(crate) batch: u64,
    pub(crate) location: std::path::PathBuf,
    pub(crate) profile: &'static str,
    pub(crate) checkpoint_limits:
        worth_query_host::facade::WorthQueryApplicationHomeCheckpointLimits,
}

pub(crate) const WORKLOADS: [&str; 8] = [
    "single_row_update",
    "session_run_update",
    "registration_insert",
    "sustained_commits_tail",
    "batch_insert",
    "point_read_warm",
    "cold_reopen_and_first_read",
    "close_clean",
];

pub(crate) fn read_id(index: u64, rows: u64) -> u64 {
    (index * 7919) % rows + 1
}

/// The Home's ordinary commits, numbered from one.
struct Committer<'h> {
    home: &'h Home,
    scope: &'h WorthQueryRequestScope,
    next: u64,
}

impl Committer<'_> {
    fn commit(&mut self) {
        self.next += 1;
        parity_home::update(self.home, self.scope, self.next, 1_000_000 + self.next);
    }
}

fn measure(media: Option<&MediaCounterObserver>, operation: impl FnOnce()) -> Sample {
    let before = media.map(MediaCounterObserver::snapshot);
    let (elapsed, allocations) = measure_allocations(|| {
        let started = Instant::now();
        operation();
        started.elapsed()
    });
    Sample {
        elapsed,
        media: media
            .zip(before)
            .map(|(m, b)| MediaCost::between(b, m.snapshot())),
        allocations,
    }
}

fn close(home: Home, execution: &worth_execution::ExecutionRequest<'_, '_>) {
    home.close(execution)
        .unwrap_or_else(|refused| panic!("clean parity Home close: {refused:?}"))
        .reclaim();
}

/// Runs one workload and returns its JSON report.
pub(crate) fn run(scenario: &Scenario) -> serde_json::Value {
    let lease = checkpoint_capture::lease(1 << 30);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    let store = scenario.durability.store(scenario.normal_interval);
    let identity = RunIdentity {
        workload: scenario.workload,
        initial_rows: scenario.rows,
        prior_checkpoints: scenario.prior_checkpoints,
        durability: scenario.durability.name(),
        profile: scenario.profile,
    };
    let location = scenario.location.clone();
    if scenario.workload == "batch_insert" {
        let slot = Arc::new(Mutex::new(None));
        let timed = Some((scenario.batch, Arc::clone(&slot)));
        let home = parity_home::create(
            location,
            store,
            scenario.checkpoint_limits,
            scenario.rows,
            timed,
            execution,
        );
        let batch = slot
            .lock()
            .unwrap()
            .take()
            .expect("the timed seed batch ran");
        let checksum = parity_home::state_checksum(&home, scenario.rows + scenario.batch);
        close(home, &execution);
        let sample = Sample {
            elapsed: batch.elapsed,
            media: None,
            allocations: batch.allocations,
        };
        let phases = serde_json::json!({ "batch_rows": scenario.batch });
        return report(&identity, &[sample], checksum, phases);
    }
    let home = parity_home::create(
        location.clone(),
        store,
        scenario.checkpoint_limits,
        scenario.rows,
        None,
        execution,
    );
    let observer = parity_home::media(&home);
    let (_cancellation, scope) = parity_home::scope();
    let mut committer = Committer {
        home: &home,
        scope: &scope,
        next: 0,
    };
    for _ in 0..scenario.prior_checkpoints {
        committer.commit();
        home.checkpoint(&execution).expect("prior checkpoint");
    }
    match scenario.workload {
        "single_row_update" | "sustained_commits_tail" => {
            (0..scenario.warmup).for_each(|_| committer.commit());
            let samples: Vec<Sample> = (0..scenario.measured)
                .map(|_| measure(Some(&observer), || committer.commit()))
                .collect();
            let checksum = parity_home::state_checksum(&home, scenario.rows);
            close(home, &execution);
            report(&identity, &samples, checksum, serde_json::json!({}))
        }
        "session_run_update" => {
            let session = parity_home::session(&home, &scope);
            let mut commit = || {
                committer.next += 1;
                parity_home::session_update(&session, 1_000_000 + committer.next);
            };
            (0..scenario.warmup).for_each(|_| commit());
            let samples: Vec<Sample> = (0..scenario.measured)
                .map(|_| measure(Some(&observer), &mut commit))
                .collect();
            drop(session);
            let checksum = parity_home::state_checksum(&home, scenario.rows);
            close(home, &execution);
            report(&identity, &samples, checksum, serde_json::json!({}))
        }
        "registration_insert" => {
            // Commit `j` opens account `rows + j` in the seeded rows' partition.
            let session = parity_home::session(&home, &scope);
            let mut opened = scenario.rows;
            let mut open = || {
                opened += 1;
                parity_home::session_open_account(&session, opened);
            };
            (0..scenario.warmup).for_each(|_| open());
            let samples: Vec<Sample> = (0..scenario.measured)
                .map(|_| measure(Some(&observer), &mut open))
                .collect();
            drop(session);
            let checksum = parity_home::state_checksum(&home, opened);
            close(home, &execution);
            report(&identity, &samples, checksum, serde_json::json!({}))
        }
        "point_read_warm" => {
            let rows = scenario.rows;
            let mut reads_sum = 0_u64;
            for index in 0..scenario.warmup {
                reads_sum += parity_home::read(&home, &scope, read_id(index, rows));
            }
            let samples: Vec<Sample> = (0..scenario.measured)
                .map(|index| {
                    measure(Some(&observer), || {
                        reads_sum += parity_home::read(&home, &scope, read_id(index, rows));
                    })
                })
                .collect();
            let checksum = parity_home::state_checksum(&home, rows);
            close(home, &execution);
            report(
                &identity,
                &samples,
                checksum,
                serde_json::json!({ "reads_sum": reads_sum }),
            )
        }
        "cold_reopen_and_first_read" => {
            (0..scenario.warmup).for_each(|_| committer.commit());
            close(home, &execution);
            let first = (scenario.rows / 2).max(1);
            let mut phases = (0, 0, 0);
            let mut reopened = None;
            let sample = measure(None, || {
                let started = Instant::now();
                let home = parity_home::reopen(
                    location.clone(),
                    store,
                    scenario.checkpoint_limits,
                    execution,
                );
                let opened = started.elapsed();
                let (_cancellation, scope) = parity_home::scope();
                let balance = parity_home::read(&home, &scope, first);
                phases = (
                    opened.as_micros(),
                    (started.elapsed() - opened).as_micros(),
                    balance,
                );
                reopened = Some(home);
            });
            let home = reopened.expect("the measured reopen served its first read");
            let checksum = parity_home::state_checksum(&home, scenario.rows);
            close(home, &execution);
            let phases = serde_json::json!({
                "reopen": phases.0 as u64, "first_read": phases.1 as u64, "first_read_balance": phases.2,
            });
            report(&identity, &[sample], checksum, phases)
        }
        "close_clean" => {
            (0..scenario.warmup).for_each(|_| committer.commit());
            let sample = measure(Some(&observer), || close(home, &execution));
            let home = parity_home::reopen(location, store, scenario.checkpoint_limits, execution);
            let checksum = parity_home::state_checksum(&home, scenario.rows);
            close(home, &execution);
            report(&identity, &[sample], checksum, serde_json::json!({}))
        }
        other => unreachable!("workload {other} is validated before running"),
    }
}
