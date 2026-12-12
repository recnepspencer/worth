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

use crate::graph::apply::Restamped;
use crate::graph::batch::Batch;
use crate::graph::bounds::{GraphKey, GraphRow, GraphStore, GraphValue};
use crate::graph::dependency::Dep;
use crate::graph::hot::ChangeStamps;
use crate::graph::node::NodeId;
use crate::graph::obligation::{
    AttemptId, Completion, Event, ObligationParts, Record, Serving, View,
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
        // Every node served has a slot; a missing one would serve no value.
        let value = self
            .branch
            .slots
            .get(node)
            .and_then(|slot| slot.value.as_ref());
        let view = self
            .branch
            .obligations
            .get(node)
            .map_or(View::Ready, |obligation| obligation.view);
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
        for (node, attempt, completion) in &batch.completions {
            self.check(*node)?;
            let record = match staged.get(&node.index()) {
                Some(record) => record,
                None => {
                    let obligation = self.branch.obligations.get(node.index());
                    &obligation.ok_or(Error::NotAsync { node: *node })?.record
                }
            };
            let succeeded = matches!(completion, Completion::Succeeded(_));
            let (next, _) = record.complete(*attempt, succeeded, now)?;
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
            let completed: Result<(), Error> = obligations.complete(node, attempt, completion, now);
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
            Some(obligation) if obligation.request != request => {}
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
        report: &mut SettleReport<V>,
    ) {
        let now = self.branch.clock;
        let Some(obligation) = self.branch.obligations.get(node) else {
            return;
        };
        let requested = obligation.request.is_some();
        let released: Vec<usize> = match requested {
            true => Vec::new(),
            false => obligation.record.waiters.iter().copied().collect(),
        };
        let branch = &mut self.branch;
        let obligations = Arc::make_mut(&mut branch.obligations);
        for waiter in released {
            obligations.step(node, Event::Release { waiter }, now);
        }
        if request_changed {
            obligations.step(node, Event::Invalidate, now);
        }
        if requested {
            for reader in branch.dependents.of(node) {
                let waits = obligations
                    .get(node)
                    .is_some_and(|obligation| obligation.record.waiters.contains(&reader));
                if !waits {
                    obligations.step(node, Event::Await { waiter: reader }, now);
                }
            }
        }
        obligations.step(node, Event::Elapse, now);
        let Some(obligation) = obligations.get(node) else {
            return;
        };
        let view = obligation.view_at(now);
        let served = match view {
            View::Ready | View::Stale => obligation.result.clone(),
            View::Loading | View::Failed => None,
        };
        let wake = obligation.record.wake(now);
        let view_changed = obligation.view != view;
        if view_changed {
            obligations.update(node, |obligation| obligation.view = view);
        }
        let value_changed = branch
            .slots
            .get(node)
            .is_some_and(|slot| slot.value != served);
        // An async node being settled is live, so its slot is always found.
        let moved = view_changed || value_changed;
        let mut restamped = Restamped {
            exact: false,
            tolerant: false,
        };
        if moved && let Some(slot) = branch.slots.get_mut(node) {
            let revision = branch.revision;
            let old = std::mem::replace(&mut slot.value, served);
            if let Some(hot) = branch.hot.get_mut(node) {
                restamped = Restamped {
                    exact: hot.stamps.exact == revision,
                    tolerant: hot.stamps.tolerant == revision,
                };
                hot.stamps = ChangeStamps::at(revision);
            }
            if branch.scratch.journaling {
                branch.scratch.keep_value(node, old);
            }
            report.changed.push(NodeId::new(node, slot.generation));
        }
        if moved {
            self.push_moved(node, restamped);
        }
        self.retime(node, wake);
    }

    /// Brings `reader`'s waits in line with its last evaluation: it waits
    /// on each async node it read that has a request, and on nothing else.
    pub(crate) fn settle_waits(&mut self, reader: usize) {
        if self.branch.obligations.is_empty() {
            return;
        }
        let read: BTreeSet<usize> = self
            .branch
            .slots
            .get(reader)
            .into_iter()
            .flat_map(|slot| slot.deps.targets.iter())
            .filter_map(|dep| match dep {
                Dep::Node { node, .. } if self.branch.obligations.get(*node).is_some() => {
                    Some(*node)
                }
                Dep::Node { .. } | Dep::Row { .. } | Dep::Range { .. } => None,
            })
            .collect();
        let mut touched = self.branch.obligations.awaited_by(reader);
        touched.extend(&read);
        Arc::make_mut(&mut self.branch.obligations).confirm(reader);
        let now = self.branch.clock;
        for node in touched {
            let wanted = read.contains(&node)
                && self
                    .branch
                    .obligations
                    .get(node)
                    .is_some_and(|obligation| obligation.request.is_some());
            let event = match (wanted, self.waits(node, reader)) {
                (true, false) => Event::Await { waiter: reader },
                (false, true) => Event::Release { waiter: reader },
                _ => continue,
            };
            let obligations = Arc::make_mut(&mut self.branch.obligations);
            let before = obligations.get(node).map(|o| o.view_at(now));
            obligations.step(node, event, now);
            let Some(obligation) = obligations.get(node) else {
                continue;
            };
            debug_assert!(
                before == Some(obligation.view_at(now)),
                "joining or leaving changed what an async node serves"
            );
            // Starting or cancelling an attempt moves its timeout. A dirty
            // async node retimes as it settles, after its due wakes fire.
            if !self.branch.marks[node] {
                let wake = obligation.record.wake(now);
                self.touch(node);
                self.retime(node, wake);
            }
        }
    }

    /// Settles the waits of every restored waiter that has not settled
    /// since it was restored, such as a lazy node nobody read: it waits on
    /// what its last evaluation read, and on nothing else.
    pub(super) fn settle_restored_waits(&mut self) {
        if self.branch.obligations.is_empty() {
            return;
        }
        for reader in Arc::make_mut(&mut self.branch.obligations).unconfirmed() {
            self.settle_waits(reader);
        }
    }

    fn waits(&self, node: usize, reader: usize) -> bool {
        self.branch
            .obligations
            .get(node)
            .is_some_and(|obligation| obligation.record.waiters.contains(&reader))
    }
}

/// The async writes of one batch, taken out of it for applying.
pub(super) struct AsyncWrites<V> {
    pub(crate) completions: Vec<(NodeId, AttemptId, Completion<V>)>,
    pub(crate) restores: Vec<ObligationParts<V>>,
}
