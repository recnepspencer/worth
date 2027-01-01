//! The counters a commit's derived settlement reports.

/// What settling one commit's derived outputs did. Rows settled across owners
/// and their own outputs are left out: only an operator's statistics count them.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DerivedReport {
    /// Distinct checkpoint targets brought into the settlement graph.
    pub loaded_targets: u64,
    /// Reader roots submitted to hydration across stages. Suppressed for witnessed rows.
    pub seed_visits: u64,
    /// Producer evaluations.
    pub evaluated: u64,
    /// Evaluations whose output came out equal, stopping propagation.
    pub cut_off: u64,
    /// Nodes found current by checking their reads, without evaluating.
    pub verified: u64,
    /// Range reads checked by their O(log N) summary.
    pub range_checks: u64,
    /// Settlement passes. Scalar chains settle together, while a new
    /// generation of subjects starts a further pass in the same commit.
    pub phases: u64,
    /// Evaluation batches, including serial fallback and projection passes.
    pub settlement_waves: usize,
    /// Kahn frontiers that executed ranked work, including partial frontiers.
    pub dag_waves: usize,
    /// Dirty ranked roots executed, counted once per frontier across layers.
    pub dag_nodes_executed: usize,
    /// Authored and prerequisite footprint projections evaluated for this commit.
    pub footprint_updates: usize,
    /// Full-branch directory scans executed to reconstruct a missing footprint index.
    pub footprint_directory_scans: u64,
    /// Ordered rank lookups performed while maintaining the scheduler frontier.
    pub rank_lookups: u64,
    /// Nodes and producer queues the scheduler looked at, over every
    /// dispatch decision of this commit. Always zero for a
    /// schema that settles rows across owners, where it would count them.
    pub scheduler_visits: u64,
    /// Largest callback batch dispatched together, capped at the worker count.
    pub max_in_flight: usize,
}

use crate::rows::RowKey;
use std::collections::BTreeMap;
use worth_signal::{NodeId, SettledRead};

/// Operator-only work for a sealed commit. Includes every disclosure class.
/// Counts accepted evaluations, excluding memo replays and abandoned proposals.
// v2-guard: plain-data
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CommitWork {
    /// Distinct authored entities changed plus independent link edits.
    pub authored_writes: u64,
    /// Named producer executions, including keyed children and excluding synthetic fields.
    pub producers_run: BTreeMap<&'static str, u64>,
    /// Distinct entities with changed derived fields or emitted rows, including retirements.
    pub derived_rows_changed: u64,
    /// Tracked producer point and output reads (including misses), plus rows in scanned ranges.
    pub rows_read: u64,
    /// Spatial index overlap probes, including probes with zero results.
    pub spatial_probes: u64,
    /// Pair decision callbacks, excluding detail callbacks.
    pub pair_checks: u64,
    /// Full draft table reads, producer body scans and settlement directory rebuilds.
    pub global_scans: u64,
}

impl CommitWork {
    pub fn executions(&self) -> u64 {
        self.producers_run.values().sum()
    }

    pub(super) fn evaluation(
        &mut self,
        state: &super::DerivedState,
        node: NodeId,
        target: super::Target,
        probes: &crate::indexes::Probes,
    ) -> Option<()> {
        let decl = state.schema.numbered(target.0).ok()?;
        if !decl.label.producer.is_empty()
            && decl.label.field.is_none()
            && decl.fixed.is_none()
            && decl.rank_input().is_none()
        {
            *self.producers_run.entry(decl.label.producer).or_default() += 1;
        }
        self.spatial_probes += probes.spatial;
        self.pair_checks += probes.pair_checks;
        for read in state.graph.recorded_reads(node).ok()? {
            match read {
                SettledRead::Row { .. } | SettledRead::Node { .. } => self.rows_read += 1,
                SettledRead::Range { keys, count, .. } => {
                    self.rows_read += count;
                    let body = RowKey::cluster_range(keys.low.scope(), keys.low.cluster());
                    self.global_scans +=
                        u64::from(keys.low == *body.start() && keys.high == *body.end());
                }
                SettledRead::Region { .. } => {}
            }
        }
        Some(())
    }
}
