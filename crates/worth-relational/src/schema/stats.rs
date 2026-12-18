//! Operator-selected settlement counters. No outputs, reads or predicate values.
use super::Schema;
use crate::Error;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use worth_id::{EntityId, SchemaAspectId};

/// Canonical evaluations and equality decisions, excluding speculative copies.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SettlementStats {
    pub executions: u64,
    pub early_cutoffs: u64,
    pub footprint_skips: u64,
}

type Selection = (u32, Option<EntityId>);
#[derive(Default)]
pub(super) struct Counters {
    entries: Mutex<BTreeMap<Selection, SettlementStats>>,
    active: AtomicBool,
    failed: AtomicBool,
}

impl Schema {
    /// Begin counting a declaration or one subject on this installed schema.
    /// Subsequent calls sample the same counter.
    pub fn settlement_stats(
        &self,
        output: SchemaAspectId,
        subject: Option<EntityId>,
    ) -> Result<SettlementStats, Error> {
        if self.0.stats.failed.load(Ordering::Relaxed) {
            return Err(Error::Producer("settlement statistics unavailable".into()));
        }
        let (number, _) = self.producer(output).ok_or(Error::UnknownAspect(output))?;
        let mut counters = self
            .0
            .stats
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        self.0.stats.active.store(true, Ordering::Release);
        Ok(*counters.entry((number, subject)).or_default())
    }

    /// Remove all selections and stop diagnostic spatial walks.
    pub fn reset_settlement_stats(&self) {
        let stats = &self.0.stats;
        let mut counters = stats.entries.lock().unwrap_or_else(PoisonError::into_inner);
        counters.clear();
        stats.active.store(false, Ordering::Release);
        stats.failed.store(false, Ordering::Relaxed);
    }

    pub(crate) fn stats_unavailable(&self) {
        self.0.stats.failed.store(true, Ordering::Relaxed);
    }

    pub(crate) fn tracing_settlement(&self) -> bool {
        self.0.stats.active.load(Ordering::Acquire)
    }

    fn count(&self, (number, id): (u32, EntityId), event: impl Fn(&mut SettlementStats)) {
        if self.tracing_settlement() {
            let mut counters = self
                .0
                .stats
                .entries
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            for key in [(number, None), (number, Some(id))] {
                if let Some(counts) = counters.get_mut(&key) {
                    event(counts);
                }
            }
        }
    }

    pub(crate) fn record_evaluation(&self, target: (u32, EntityId), equal: bool) {
        self.count(target, |c| {
            c.executions += 1;
            c.early_cutoffs += u64::from(equal);
        });
    }

    pub(crate) fn record_skip(&self, target: (u32, EntityId)) {
        self.count(target, |c| c.footprint_skips += 1);
    }
}
