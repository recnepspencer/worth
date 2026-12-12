//! Async nodes on the graph: their requests, who waits on them, and what
//! they serve.
//!
//! A node waits on an async node exactly while its last evaluation read it
//! and the async node has a request; each settlement brings the obligation
//! into line. Joining or leaving never changes what an async node serves,
//! so readers that settled earlier in the same settlement stay consistent.
//! What an async node serves changes only while it settles itself: after its
//! request changed, an attempt ended, or the clock moved.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use worth_id::Stamp;

use crate::graph::batch::Batch;
use crate::graph::bounds::{GraphKey, GraphRow, GraphStore, GraphValue};
use crate::graph::node::NodeId;
use crate::graph::obligation::{
    Completion, CompletionToken, Event, ObligationParts, Phase, Record, Serving, View,
};
use crate::graph::report::{Invalidation, SettleReport};
use crate::graph::Graph;
use crate::Error;

impl<K: GraphKey, V: GraphValue, R: GraphRow, N: GraphStore<K, R>> Graph<K, V, R, N> {
    /// What `node` serves its readers as it last settled. A node that is
    /// not async serves its output, once it has one.
    pub fn serving(&self, node: NodeId) -> Result<Serving<'_, V>, Error<N::Error>> {
        self.check(node)?;
        Ok(self.served(node.index()))
    }

    pub(super) fn served(&self, node: usize) -> Serving<'_, V> {
        let Some(slot) = self.branch.slots.get(node) else {
            return Serving::Loading;
        };
        let value = slot.value.as_ref();
        let view = if let Some(obligation) = self.branch.obligations.get(node) {
            // Unread subjects have no expiry wake. Recheck on the first read
            // before demand reconciliation can reinstall a timer.
            if obligation.view == View::Stale
                && obligation.view_at(self.branch.clock) != View::Stale
            {
                View::Loading
            } else {
                obligation.view
            }
        } else if slot.withheld() {
            View::Loading
        } else {
            View::Ready
        };
        match (view, value) {
            (View::Ready, Some(value)) => Serving::Ready(value),
            (View::Stale, Some(value)) => Serving::StaleWhileRevalidating(value),
            (View::Failed, _) => Serving::Failed,
            _ => Serving::Loading,
        }
    }

    /// Every async node's obligation, in node order, as plain data.
    pub fn export_obligations(&self) -> Vec<ObligationParts<V>> {
        self.branch.obligations.export(|node| self.id(node))
    }

    /// Replaces the obligations `parts` describe, as one commit at `stamp`:
    /// each named async node then serves what its restored record allows.
    /// Refuses, with no effect, a stale stamp, a node that is not async or
    /// is named twice, and any record no sequence of transitions could
    /// have produced, whose waiters are not derived nodes, or that has
    /// issued more than `u64::MAX / 2` attempts, which leaves every
    /// restored obligation room for more attempts than any run can start.
    pub fn hydrate_obligations(
        &mut self,
        stamp: Stamp,
        parts: Vec<ObligationParts<V>>,
    ) -> Result<Invalidation, Error<N::Error>> {
        let mut batch = Batch::new();
        batch.restores = parts;
        self.commit(stamp, batch)
    }

    /// Refuses `batch`'s completions and restores unless every one applies.
    pub(super) fn admit_async(&self, batch: &Batch<K, V, R, N>) -> Result<(), Error<N::Error>> {
        let now = batch.clock.unwrap_or(self.branch.clock);
        let mut staged: BTreeMap<usize, Record> = BTreeMap::new();
        for (node, token, completion) in &batch.completions {
            self.check(*node)?;
            let obligation = self
                .branch
                .obligations
                .get(node.index())
                .ok_or(Error::NotAsync { node: *node })?;
            if !obligation
                .issued
                .as_ref()
                .is_some_and(|issued| issued.matches(token))
            {
                return Err(Error::StaleAttempt {
                    current: obligation
                        .issued
                        .as_ref()
                        .map(|issued| issued.attempt.get()),
                    presented: token.attempt.get(),
                });
            }
            let record = match staged.get(&node.index()) {
                Some(record) => record,
                None => &obligation.record,
            };
            let succeeded = matches!(completion, Completion::Succeeded(_));
            let (next, _) = record.complete(token.attempt, succeeded, now)?;
            staged.insert(node.index(), next);
        }
        let mut restored = BTreeSet::new();
        for part in &batch.restores {
            self.check(part.node)?;
            self.branch.obligations.restored(part)?;
            let derived = |waiter: &NodeId| {
                self.check(*waiter).is_ok() && !self.schema.is_input(waiter.index())
            };
            if !part.waiters.iter().all(derived) {
                return Err(Error::InvalidRecord { node: part.node });
            }
            if !restored.insert(part.node) {
                return Err(Error::DuplicateObligation { node: part.node });
            }
        }
        Ok(())
    }

    /// Applies admitted completions and restores; each node they touch
    /// enters the dirty cone, to serve its new state when it settles.
    pub(super) fn write_async(&mut self, batch_async: AsyncWrites<V>, seeds: &mut Vec<usize>) {
        if batch_async.completions.is_empty() && batch_async.restores.is_empty() {
            return;
        }
        let now = self.branch.clock;
        let obligations = Arc::make_mut(&mut self.branch.obligations);
        for (node, attempt, completion) in batch_async.completions {
            let completed: Result<(), Error> =
                obligations.complete(node, attempt.attempt, completion, now);
            debug_assert!(completed.is_ok(), "admitted completion refused");
            seeds.push(node.index());
        }
        for part in batch_async.restores {
            let node = part.node.index();
            // The restored request is checked against the reads again; each
            // restored waiter is checked against its reads by the end of the
            // next settlement.
            if let Some(slot) = self.branch.slots.get_mut(node) {
                slot.evaluated = false;
            }
            seeds.push(node);
            let restored: Result<_, Error> = obligations.restored(&part);
            if let Ok(record) = restored {
                obligations.restore(part, record);
            }
        }
    }

    /// Takes a newly computed request; whether it differs from the last.
    pub(super) fn take_request(&mut self, node: usize, request: Option<V>) -> bool {
        match self.branch.obligations.get(node) {
            Some(obligation) if obligation.request != request || obligation.record.deferred => {}
            _ => return false,
        }
        Arc::make_mut(&mut self.branch.obligations)
            .update(node, |obligation| obligation.request = request);
        true
    }

    /// Brings the obligation of async node `node` up to date as it settles:
    /// a changed request invalidates it, its waiters follow its readers,
    /// due timeouts and retries fire, and what it serves is recomputed.
    pub(super) fn settle_async(
        &mut self,
        node: usize,
        request_changed: bool,
        poll: bool,
        report: &mut SettleReport<V>,
    ) -> Result<(), Error<N::Error>> {
        let now = self.branch.clock;
        let Some(before) = self.branch.obligations.get(node) else {
            return Ok(());
        };
        let branch = &mut self.branch;
        let obligations = Arc::make_mut(&mut branch.obligations);
        obligations.track(node);
        if before.request.is_none() {
            for &waiter in &before.record.waiters {
                obligations.detach(node, waiter);
            }
            obligations.cancel_unread(node);
            if request_changed {
                // A withdrawn request has no authority to serve even a
                // stale value. Preserve the identity counter across reopen.
                obligations.update(node, |o| {
                    o.result = None;
                    o.record.withdraw();
                });
            }
        }
        // A poll while busy is one bit of work. A retry consumes it, and
        // only a later period can reopen a failed generation.
        let refresh = !request_changed
            && !before.record.deferred
            && before.request.is_some()
            && (poll || before.pending_refresh);
        let busy = matches!(before.record.phase, Phase::Running { .. });
        let pending = refresh && busy && !before.record.expired(now);
        if pending != before.pending_refresh {
            obligations.update(node, |o| o.pending_refresh = pending);
        }
        if (request_changed && before.request.is_some())
            || (refresh && matches!(before.record.phase, Phase::Ready)
                || poll && matches!(before.record.phase, Phase::Failed { .. }))
        {
            obligations.step(node, Event::Invalidate, now)?;
        }
        obligations.step(node, Event::Elapse, now)?;
        let Some(obligation) = obligations.get(node) else {
            return Ok(());
        };
        let view = if obligation.request.is_some() {
            obligation.view_at(now)
        } else {
            View::Loading
        };
        let served = match view {
            View::Ready | View::Stale => obligation.result.clone(),
            View::Loading | View::Failed => None,
        };
        let view_changed = obligation.view != view;
        if view_changed {
            obligations.update(node, |obligation| obligation.view = view);
        }
        if view_changed
            || branch
                .slots
                .get(node)
                .is_some_and(|slot| slot.value != served)
        {
            self.publish(node, served, view_changed, report);
        }
        Ok(())
    }
}

/// The async writes of one batch, taken out of it for applying.
pub(super) struct AsyncWrites<V> {
    pub(crate) completions: Vec<(NodeId, CompletionToken, Completion<V>)>,
    pub(crate) restores: Vec<ObligationParts<V>>,
}
