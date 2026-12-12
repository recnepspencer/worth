//! Reconcile final reader sets at the settlement boundary. A reader
//! switching away and its replacement may settle in either order.

use std::collections::BTreeSet;
use std::sync::Arc;

use super::bounds::{GraphKey, GraphRow, GraphStore, GraphValue};
use super::dependency::Dep;
use super::obligation::{Event, Phase};
use super::Graph;
use crate::Error;

impl<K: GraphKey, V: GraphValue, R: GraphRow, N: GraphStore<K, R>> Graph<K, V, R, N> {
    /// Mark the async targets on both sides of a read-set replacement.
    pub(super) fn track_demand(&mut self, reader: usize) {
        let branch = &mut self.branch;
        if branch.obligations.is_empty() {
            return;
        }
        let Some(slot) = branch.slots.get(reader) else {
            return;
        };
        for dep in slot.deps.targets.iter() {
            if let Dep::Node { node, .. } = dep
                && branch.obligations.get(*node).is_some()
            {
                Arc::make_mut(&mut branch.obligations).track(*node);
            }
        }
    }

    /// Removals cannot leave an index entry pointing into a reused slot.
    pub(super) fn release_removed(&mut self, reader: usize) {
        if self.branch.obligations.is_empty() {
            return;
        }
        for node in self.branch.obligations.awaited_by(reader) {
            let table = Arc::make_mut(&mut self.branch.obligations);
            table.detach(node, reader);
            table.track(node);
        }
    }

    pub(super) fn settle_waits(&mut self) -> Result<(), Error<N::Error>> {
        if self.branch.obligations.is_empty() {
            return Ok(());
        }
        let now = self.branch.clock;
        let touched = Arc::make_mut(&mut self.branch.obligations).unconfirmed();
        for node in touched {
            let Some(before) = self.branch.obligations.get(node) else {
                continue;
            };
            let readers: BTreeSet<_> = self.branch.dependents.of(node).collect();
            let table = Arc::make_mut(&mut self.branch.obligations);
            if before.request.is_some() {
                for &waiter in readers.difference(&before.record.waiters) {
                    table.step(node, Event::Await { waiter }, now)?;
                }
            }
            for &waiter in before.record.waiters.difference(&readers) {
                table.detach(node, waiter);
            }
            if readers.is_empty() {
                table.cancel_unread(node);
            }
            if readers.is_empty() && before.pending_refresh {
                table.update(node, |o| o.pending_refresh = false);
            }
            if !self.branch.marks[node]
                && let Some(current) = table.get(node)
            {
                let wake = if readers.is_empty() {
                    None
                } else {
                    // A busy poll already has its one refresh. During backoff
                    // the retry itself consumes all missed periods.
                    let gate = current.gate_wake.filter(|_| {
                        !current.pending_refresh
                            && !matches!(current.record.phase, Phase::Backoff { .. })
                    });
                    current
                        .record
                        .wake(now)
                        .into_iter()
                        .chain(gate)
                        .min()
                        .map(|wake| wake.max(now))
                };
                self.touch(node);
                self.retime(node, wake);
            }
        }
        Ok(())
    }
}
