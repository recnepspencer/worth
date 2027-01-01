//! Operator-selected settlement counters. No outputs, reads or predicate values.
mod attempts;
pub use attempts::{AttemptScope, AttemptStats, Attempts};

use super::Schema;
use crate::Error;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use worth_id::{EntityId, SchemaAspectId};

/// One sample of a selection's counters. Only [`attempts`](Self::attempts)
/// and `preview_executions` count settlements that landed nothing.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SettlementStats {
    pub origin: SampleOrigin,
    pub counts: SettlementCounts,
}

/// Which counter a sample was taken from. Two samples compare only within
/// one open home, between two resets, for one selection.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SampleOrigin {
    run: u64,
    generation: u64,
    selection: Selection,
}

// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SettlementCounts {
    /// Callbacks commits completed.
    pub executions: u64,
    /// Callbacks completed for anything but a commit.
    pub preview_executions: u64,
    pub group_key_visits: u64,
    pub component_joins: u64,
    pub component_splits: u64,
    pub component_visits: u64,
    pub early_cutoffs: u64,
    pub footprint_skips: u64,
    pub probe_candidates: u64,
    pub probe_hits: u64,
    pub footprint_directory_scans: u64,
    pub attempts: Attempts,
}

impl SettlementCounts {
    /// Componentwise difference, refused if any count went backwards.
    pub fn checked_sub(self, before: Self) -> Option<Self> {
        Some(Self {
            executions: self.executions.checked_sub(before.executions)?,
            preview_executions: (self.preview_executions).checked_sub(before.preview_executions)?,
            group_key_visits: self.group_key_visits.checked_sub(before.group_key_visits)?,
            component_joins: self.component_joins.checked_sub(before.component_joins)?,
            component_splits: self.component_splits.checked_sub(before.component_splits)?,
            component_visits: self.component_visits.checked_sub(before.component_visits)?,
            early_cutoffs: self.early_cutoffs.checked_sub(before.early_cutoffs)?,
            footprint_skips: self.footprint_skips.checked_sub(before.footprint_skips)?,
            probe_candidates: self.probe_candidates.checked_sub(before.probe_candidates)?,
            probe_hits: self.probe_hits.checked_sub(before.probe_hits)?,
            footprint_directory_scans: self
                .footprint_directory_scans
                .checked_sub(before.footprint_directory_scans)?,
            attempts: self.attempts.since(before.attempts)?,
        })
    }
}

type Selection = (u32, Option<EntityId>);
#[derive(Default)]
pub(super) struct Counters {
    transaction_work: AtomicBool,
    shared: Mutex<BTreeMap<&'static str, (u64, u64)>>,
    entries: Mutex<BTreeMap<Selection, SettlementCounts>>,
    run: OnceLock<u64>,
    resets: AtomicU64,
    rank_reads: AtomicU64,
    reduction_reads: AtomicU64,
    reach_rows: AtomicU64,
    reach_edges: AtomicU64,
    directory_scans: AtomicU64,
    active: AtomicBool,
    failed: AtomicBool,
}

impl Schema {
    /// The same declarations with counters of their own, all at zero. Every
    /// open home takes one, so no other home of the program counts in it.
    pub fn counting_apart(&self) -> Self {
        Self(self.0.clone(), Arc::default())
    }

    /// Begin counting a declaration or one subject in this open home.
    /// Subsequent calls sample the same counter.
    pub fn settlement_stats(
        &self,
        output: SchemaAspectId,
        subject: Option<EntityId>,
    ) -> Result<SettlementStats, Error> {
        if self.1.failed.load(Ordering::Relaxed) {
            return Err(Error::Corrupt("settlement statistics"));
        }
        let (number, _) = self.producer(output).ok_or(Error::UnknownAspect(output))?;
        let stats = &*self.1;
        let mut counters = stats.entries.lock().unwrap_or_else(PoisonError::into_inner);
        stats.active.store(true, Ordering::Release);
        let selection = (number, subject);
        let mut counts = *counters.entry(selection).or_default();
        counts.footprint_directory_scans = stats.directory_scans.load(Ordering::Relaxed);
        counts.executions = counts.attempts.canonical.executions;
        counts.early_cutoffs = counts.attempts.canonical.equal_outputs;
        counts.preview_executions = counts.attempts.preview_executions();
        let origin = SampleOrigin {
            run: *stats.run.get_or_init(next_run),
            generation: stats.resets.load(Ordering::Relaxed),
            selection,
        };
        Ok(SettlementStats { origin, counts })
    }

    /// Closed calculations run and stopped since open or reset, including
    /// speculative attempts. Reuse does not run a calculation.
    pub fn shared_attempts(&self, name: &'static str) -> (u64, u64) {
        self.1
            .shared
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(name)
            .copied()
            .unwrap_or_default()
    }

    pub(crate) fn record_shared(&self, name: &'static str, stopped: bool) {
        let mut calls = self.1.shared.lock().unwrap_or_else(PoisonError::into_inner);
        let counts = calls.entry(name).or_default();
        counts.0 += 1;
        counts.1 += u64::from(stopped);
    }

    /// Range reads attempted after reduction disclosure checks.
    pub fn reduction_reads(&self) -> u64 {
        self.1.reduction_reads.load(Ordering::Relaxed)
    }
    pub(crate) fn record_reduction_read(&self) {
        self.1.reduction_reads.fetch_add(1, Ordering::Relaxed);
    }

    /// Rank cells examined by normalization, including speculative attempts.
    pub fn rank_reads(&self) -> u64 {
        self.1.rank_reads.load(Ordering::Relaxed)
    }

    pub(crate) fn record_rank_read(&self) {
        self.1.rank_reads.fetch_add(1, Ordering::Relaxed);
    }

    /// Rows entered and disclosed edges consumed by bounded searches.
    pub fn reach_visits(&self) -> (u64, u64) {
        let stats = &*self.1;
        (
            stats.reach_rows.load(Ordering::Relaxed),
            stats.reach_edges.load(Ordering::Relaxed),
        )
    }

    pub(crate) fn record_reach(&self, rows: usize, edges: usize) {
        let stats = &*self.1;
        stats
            .reach_rows
            .fetch_add(worth_id::usize_to_u64(rows), Ordering::Relaxed);
        stats
            .reach_edges
            .fetch_add(worth_id::usize_to_u64(edges), Ordering::Relaxed);
    }

    pub(crate) fn record_directory_scans(&self, count: u64) {
        if count != 0 {
            self.1.directory_scans.fetch_add(count, Ordering::Relaxed);
        }
    }

    /// Remove all selections and stop diagnostic spatial walks.
    pub fn reset_settlement_stats(&self) {
        let stats = &*self.1;
        let mut counters = stats.entries.lock().unwrap_or_else(PoisonError::into_inner);
        counters.clear();
        stats
            .shared
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        stats.resets.fetch_add(1, Ordering::Relaxed);
        stats.directory_scans.store(0, Ordering::Relaxed);
        stats.active.store(false, Ordering::Release);
        stats.failed.store(false, Ordering::Relaxed);
    }

    pub(crate) fn stats_unavailable(&self) {
        self.1.failed.store(true, Ordering::Relaxed);
    }

    /// Subscribe before opening a transaction to include work in its operator event.
    pub fn observe_transaction_work(&self) {
        self.1.transaction_work.store(true, Ordering::Release);
    }

    pub(crate) fn observing_work(&self) -> bool {
        self.1.transaction_work.load(Ordering::Acquire)
    }

    pub(crate) fn tracing_settlement(&self) -> bool {
        self.1.active.load(Ordering::Acquire)
    }

    /// Transitions belong to the partition as a whole. Visits are
    /// additionally attributable to individual members.
    pub(crate) fn count_components(
        &self,
        number: u32,
        splits: usize,
        joins: usize,
        visits: &BTreeMap<EntityId, usize>,
    ) {
        use worth_id::usize_to_u64;
        let mut entries = (self.1.entries.lock()).unwrap_or_else(PoisonError::into_inner);
        if let Some(stats) = entries.get_mut(&(number, None)) {
            stats.component_splits += usize_to_u64(splits);
            stats.component_joins += usize_to_u64(joins);
            stats.component_visits += usize_to_u64(visits.values().sum());
        }
        for (&id, &count) in visits {
            if let Some(stats) = entries.get_mut(&(number, Some(id))) {
                stats.component_visits += usize_to_u64(count);
            }
        }
    }

    pub(crate) fn count(&self, target: (u32, EntityId), event: impl Fn(&mut SettlementCounts)) {
        let (number, id) = target;
        if self.tracing_settlement() {
            let stats = &*self.1;
            let mut counters = stats.entries.lock().unwrap_or_else(PoisonError::into_inner);
            for key in [(number, None), (number, Some(id))] {
                if let Some(counts) = counters.get_mut(&key) {
                    event(counts);
                }
            }
        }
    }
    pub(crate) fn count_attempt(
        &self,
        scope: AttemptScope,
        target: (u32, EntityId),
        event: impl Fn(&mut AttemptStats),
    ) {
        self.count(target, |counts| event(counts.attempts.of(scope)));
    }
}

/// No two open homes of a process share a run.
fn next_run() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}
