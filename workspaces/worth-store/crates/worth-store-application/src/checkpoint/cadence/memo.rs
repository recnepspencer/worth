//! One exact not-due inspection carried forward by Store journal growth.
//!
//! Uncovered entries never change while their coverage stays put, so a
//! complete inspection's per-journal payload bytes stay exact. Store growth
//! adds the exact payload of every entry committed since, and is issued only
//! while it matches the selected root. Every other trigger is re-evaluated in
//! full. Any doubt answers `false`, and the caller runs the actual inspection.
use super::{home_trigger_due, name, names, CheckpointCadence, Limits, JOURNAL_COUNT};
use worth_store::physical_runtime::{OrderedJournalGrowth, ServingPhysicalRuntime};

#[derive(Clone, Copy, Debug)]
pub(crate) struct CadenceMemo {
    covered: [u64; JOURNAL_COUNT],
    uncovered_payload_bytes: [u64; JOURNAL_COUNT],
    growth: [OrderedJournalGrowth; JOURNAL_COUNT],
}

impl CadenceMemo {
    /// Retained only for a complete not-due inspection whose heads every
    /// journal's growth still ends at.
    pub(crate) fn after_inspection(
        serving: &ServingPhysicalRuntime,
        covered: [u64; JOURNAL_COUNT],
        cadence: &CheckpointCadence,
    ) -> Option<Self> {
        if cadence.due {
            return None;
        }
        let growth = serving.ordered_journal_growth(names().map(name))?;
        let mut uncovered_payload_bytes = [0; JOURNAL_COUNT];
        for ((bytes, observation), growth) in uncovered_payload_bytes
            .iter_mut()
            .zip(&cadence.journals)
            .zip(&growth)
        {
            if observation.head != growth.head() {
                return None;
            }
            *bytes = observation.uncovered_payload_bytes?;
        }
        Some(Self {
            covered,
            uncovered_payload_bytes,
            growth,
        })
    }

    /// True only when the actual inspection would now report not due.
    pub(crate) fn proves_not_due(
        &self,
        serving: &ServingPhysicalRuntime,
        covered: [u64; JOURNAL_COUNT],
        uncovered_wal_bytes: u64,
        limits: Limits,
    ) -> bool {
        if covered != self.covered || home_trigger_due(serving, uncovered_wal_bytes, limits) {
            return false;
        }
        let Some(growth) = serving.ordered_journal_growth(names().map(name)) else {
            return false;
        };
        let mut total = 0u64;
        for index in 0..JOURNAL_COUNT {
            let Some(added) = growth[index].payload_bytes_since(&self.growth[index]) else {
                return false;
            };
            let Some(entries) = growth[index].head().checked_sub(covered[index]) else {
                return false;
            };
            if entries >= limits.entries().get() {
                return false;
            }
            let Some(sum) = total
                .checked_add(self.uncovered_payload_bytes[index])
                .and_then(|total| total.checked_add(added))
            else {
                return false;
            };
            total = sum;
        }
        total < limits.payload_bytes().get()
    }
}
