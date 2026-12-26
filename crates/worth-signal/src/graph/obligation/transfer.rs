//! Obligations as plain data, exported for inspection, and the consistency
//! check every recorded transition keeps.

use super::{ObligationParts, ObligationTable, Phase, Supersede};
use crate::graph::obligation::record::Record;
use crate::graph::NodeId;

impl<V: Clone> ObligationTable<V> {
    /// Every obligation in node order, naming nodes through `id_of`.
    pub(in crate::graph) fn export(
        &self,
        id_of: impl Fn(usize) -> NodeId,
    ) -> Vec<ObligationParts<V>> {
        self.entries
            .iter()
            .map(|entry| {
                let Ok((_, obligation)) = entry;
                let record = &obligation.record;
                ObligationParts {
                    node: obligation.id,
                    issued: obligation.issued.clone(),
                    phase: record.phase,
                    next_attempt: record.next_attempt,
                    waiters: record.waiters.iter().map(|w| id_of(*w)).collect(),
                    request: obligation.request.clone(),
                    result: obligation.result.clone(),
                    stale_since: record.stale_since,
                    rerun: record.rerun,
                    deferred: record.deferred,
                }
            })
            .collect()
    }
}

impl Record {
    /// Check the phase and attempt history. A pull or committed rerun can
    /// leave demand awaiting dispatch.
    pub(crate) fn is_consistent(&self, reconciling: bool) -> bool {
        // A removed reader's slot is gone immediately. Its replacement
        // can still be discovered in this settlement.
        let demanded = reconciling || !self.waiters.is_empty();
        let limit = self.policy.retry.limit;
        let next = self.next_attempt;
        let issued = |count: u32| next >= u64::from(count);
        let phase_ok = match self.phase {
            Phase::Idle => !self.published && next == 0,
            Phase::Running {
                attempt,
                try_number,
                deadline,
            } => {
                // The running attempt is always the last one issued.
                attempt.get().checked_add(1) == Some(next)
                    && issued(try_number)
                    && try_number > 0
                    && limit.permits_retry(try_number - 1)
                    && deadline.is_some() == self.policy.timeout.is_some()
                    && demanded
            }
            Phase::Backoff { failed, .. } => {
                failed > 0 && limit.permits_retry(failed) && issued(failed) && demanded
            }
            Phase::Ready => self.published && issued(1),
            // Tries are left over when the next would start past the last tick.
            Phase::Failed { tries } => tries > 0 && limit.permits_retry(tries - 1) && issued(tries),
            Phase::Cancelled => issued(1) || !self.published,
        };
        let rerun_ok = !self.rerun
            || (self.running().is_some()
                && self.policy.supersede == Supersede::AfterCurrent
                && self.stale_since.is_some());
        let deferred_ok = !self.deferred
            || (!self.rerun
                && match self.phase {
                    Phase::Idle => true,
                    Phase::Running { .. } => {
                        self.policy.supersede == Supersede::AfterCurrent
                            && self.stale_since.is_some()
                    }
                    Phase::Ready | Phase::Cancelled => next == 0 || self.stale_since.is_some(),
                    Phase::Failed { .. } | Phase::Backoff { .. } => false,
                });
        let current_only_ready =
            !self.published || self.stale_since.is_some() || self.phase == Phase::Ready;
        phase_ok
            && deferred_ok
            && rerun_ok
            && current_only_ready
            && (self.stale_since.is_none() || next > 0)
    }
}
