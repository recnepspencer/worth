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

use worth_id::Stamp;

use crate::graph::batch::Batch;
use crate::graph::dependency::Dep;
use crate::graph::node::NodeId;
use crate::graph::report::{Invalidation, SettleReport};
use crate::graph::slot::ChangeStamps;
use crate::graph::Graph;
use crate::obligation::{AttemptId, Completion, Event, ObligationParts, Record, Serving, View};
use crate::Error;

impl<K, V> Graph<K, V>
where
    K: Ord + Clone + Send + Sync,
    V: Clone + PartialEq + Send + Sync,
{
    /// What `node` serves its readers as it last settled. A node that is
    /// not async serves its output, once it has one.
    pub fn serving(&self, node: NodeId) -> Result<Serving<'_, V>, Error> {
        self.slot(node)?;
        Ok(self.served(node.index()))
    }

    pub(crate) fn served(&self, node: usize) -> Serving<'_, V> {
        let value = self.nodes[node].value.as_ref();
        let view = self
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
        self.obligations.export()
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
    ) -> Result<Invalidation, Error> {
        let mut batch = Batch::new();
        batch.restores = parts;
        self.commit(stamp, batch)
    }

    /// Refuses `batch`'s completions and restores unless every one applies.
    pub(crate) fn admit_async(&self, batch: &Batch<K, V>) -> Result<(), Error> {
        let now = batch.clock.unwrap_or(self.clock);
        let mut staged: BTreeMap<usize, Record> = BTreeMap::new();
        for (node, attempt, completion) in &batch.completions {
            self.slot(*node)?;
            let record = match staged.get(&node.index()) {
                Some(record) => record,
                None => {
                    let obligation = self.obligations.get(node.index());
                    &obligation.ok_or(Error::NotAsync { node: *node })?.record
                }
            };
            let succeeded = matches!(completion, Completion::Succeeded(_));
            let (next, _) = record.complete(*attempt, succeeded, now)?;
            staged.insert(node.index(), next);
        }
        let mut restored = BTreeSet::new();
        for part in &batch.restores {
            self.slot(part.node)?;
            self.obligations.restored(part)?;
            let derived = |waiter: &NodeId| {
                self.nodes
                    .get(waiter.index())
                    .is_some_and(|slot| slot.derived().is_some())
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
    pub(crate) fn write_async(&mut self, batch_async: AsyncWrites<V>, seeds: &mut Vec<usize>) {
        let now = self.clock;
        for (node, attempt, completion) in batch_async.completions {
            let completed = self
                .obligations
                .complete(node.index(), attempt, completion, now);
            debug_assert!(completed.is_ok(), "admitted completion refused");
            seeds.push(node.index());
        }
        for part in batch_async.restores {
            let node = part.node.index();
            // The restored request is checked against the reads again; each
            // restored waiter is checked against its reads by the end of the
            // next settlement.
            self.nodes[node].evaluated = false;
            seeds.push(node);
            if let Ok(record) = self.obligations.restored(&part) {
                self.obligations.restore(part, record);
            }
        }
    }

    /// Takes a newly computed request; whether it differs from the last.
    pub(crate) fn take_request(&mut self, node: usize, request: Option<V>) -> bool {
        let Some(obligation) = self.obligations.get_mut(node) else {
            return false;
        };
        let changed = obligation.request != request;
        obligation.request = request;
        changed
    }

    /// Brings the obligation of async node `node` up to date as it settles:
    /// a changed request invalidates it, its waiters follow its readers,
    /// due timeouts and retries fire, and what it serves is recomputed.
    pub(crate) fn settle_async(
        &mut self,
        node: usize,
        request_changed: bool,
        report: &mut SettleReport<V>,
    ) {
        let now = self.clock;
        let Some(obligation) = self.obligations.get(node) else {
            return;
        };
        let requested = obligation.request.is_some();
        if !requested {
            for waiter in obligation.record.waiters.clone() {
                self.obligations.step(node, Event::Release { waiter }, now);
            }
        }
        if request_changed {
            self.obligations.step(node, Event::Invalidate, now);
        }
        if requested {
            for &reader in &self.dependents[node] {
                if !self.waits(node, reader) {
                    self.obligations
                        .step(node, Event::Await { waiter: reader }, now);
                }
            }
        }
        self.obligations.step(node, Event::Elapse, now);
        let Some(obligation) = self.obligations.get_mut(node) else {
            return;
        };
        let view = obligation.view_at(now);
        let served = match view {
            View::Ready | View::Stale => obligation.result.clone(),
            View::Loading | View::Failed => None,
        };
        let wake = obligation.record.wake(now);
        let changed = obligation.view != view || self.nodes[node].value != served;
        obligation.view = view;
        if changed {
            let slot = &mut self.nodes[node];
            slot.value = served;
            slot.stamps = ChangeStamps {
                exact: self.revision,
                tolerant: self.revision,
            };
            report.changed.push(NodeId::new(node));
        }
        self.retime(node, wake);
    }

    /// Brings `reader`'s waits in line with its last evaluation: it waits
    /// on each async node it read that has a request, and on nothing else.
    pub(crate) fn settle_waits(&mut self, reader: usize) {
        if self.obligations.is_empty() {
            return;
        }
        self.obligations.confirm(reader);
        let read: BTreeSet<usize> = self.nodes[reader]
            .deps
            .iter()
            .filter_map(|dep| match dep {
                Dep::Node { node, .. } if self.obligations.get(*node).is_some() => Some(*node),
                _ => None,
            })
            .collect();
        let mut touched = self.obligations.awaited_by(reader);
        touched.extend(&read);
        let now = self.clock;
        for node in touched {
            let wanted = read.contains(&node)
                && self
                    .obligations
                    .get(node)
                    .is_some_and(|obligation| obligation.request.is_some());
            let event = match (wanted, self.waits(node, reader)) {
                (true, false) => Event::Await { waiter: reader },
                (false, true) => Event::Release { waiter: reader },
                _ => continue,
            };
            let before = self.obligations.get(node).map(|o| o.view_at(now));
            self.obligations.step(node, event, now);
            let Some(obligation) = self.obligations.get(node) else {
                continue;
            };
            debug_assert!(
                before == Some(obligation.view_at(now)),
                "joining or leaving changed what an async node serves"
            );
            // Starting or cancelling an attempt moves its timeout. A dirty
            // async node retimes as it settles, after its due wakes fire.
            if !self.marks[node] {
                let wake = obligation.record.wake(now);
                self.retime(node, wake);
            }
        }
    }

    /// Settles the waits of every restored waiter that has not settled
    /// since it was restored, such as a lazy node nobody read: it waits on
    /// what its last evaluation read, and on nothing else.
    pub(crate) fn settle_restored_waits(&mut self) {
        for reader in self.obligations.unconfirmed() {
            self.settle_waits(reader);
        }
    }

    fn waits(&self, node: usize, reader: usize) -> bool {
        self.obligations
            .get(node)
            .is_some_and(|obligation| obligation.record.waiters.contains(&reader))
    }
}

/// The async writes of one batch, taken out of it for applying.
pub(crate) struct AsyncWrites<V> {
    pub(crate) completions: Vec<(NodeId, AttemptId, Completion<V>)>,
    pub(crate) restores: Vec<ObligationParts<V>>,
}
