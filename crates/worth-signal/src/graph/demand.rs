//! Reconcile final reader sets at the settlement boundary. A reader
//! switching away and its replacement may settle in either order.

use std::collections::BTreeSet;
use std::sync::Arc;
use worth_ptree::RegionLaw;

use worth_exec::{ChargedBytes, Work};

use super::bounds::{GraphKey, GraphRow, GraphStore, GraphValue};
use super::dependency::Dep;
use super::obligation::Phase;
use super::report::SettleReport;
use super::Graph;
use crate::StoreFault;

impl<K: GraphKey, V: GraphValue, R: GraphRow, N: GraphStore<K, R>, G: RegionLaw>
    Graph<K, V, R, N, G>
{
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

    /// A pull can confirm demand and arm the wake, but only an eager
    /// settlement can hand work to the driver. Charge the entire handoff
    /// before issuing any identity so a stopped settlement can resume.
    pub(super) fn settle_waits(
        &mut self,
        handoff: Option<(&Work, &mut SettleReport<V>)>,
    ) -> Result<(), StoreFault<N::Error>> {
        if self.branch.obligations.is_empty() && !self.branch.obligations.has_cancellations() {
            return Ok(());
        }
        let now = self.branch.clock;
        let touched = Arc::make_mut(&mut self.branch.obligations).take_unconfirmed();
        let mut ready = Vec::new();
        for node in touched {
            if !self.confirm_readers(node) {
                continue;
            }
            let Some(current) = self.branch.obligations.get(node) else {
                continue;
            };
            if self.branch.marks[node] {
                // A partial pull can leave another demanded request dirty.
                Arc::make_mut(&mut self.branch.obligations).track(node);
            } else if current.request.is_some()
                && let Some(number) = current.record.due(now)
            {
                if handoff.is_some() {
                    ready.push((current, number));
                } else {
                    Arc::make_mut(&mut self.branch.obligations).track(node);
                    self.arm(node, current.record.deadline(now)?);
                }
            } else {
                self.arm(node, None);
            }
        }
        let Some((work, report)) = handoff else {
            return Ok(());
        };
        let table = Arc::make_mut(&mut self.branch.obligations);
        if !ready.is_empty()
            && let Err(error) = work.charge(worth_id::usize_to_u64(ready.len()), ChargedBytes::ZERO)
        {
            for (o, _) in ready {
                table.track(o.id.index());
            }
            return Err(error.into());
        }
        report.commands = table.take_cancellations();
        for (o, number) in ready {
            let table = Arc::make_mut(&mut self.branch.obligations);
            report.commands.push(table.dispatch(&o, number, now)?);
            self.arm(o.id.index(), None);
        }
        Ok(())
    }

    /// Readers can need a gate wake even before the first request exists.
    fn confirm_readers(&mut self, node: usize) -> bool {
        let Some(before) = self.branch.obligations.get(node) else {
            return false;
        };
        let readers: BTreeSet<_> = self.branch.dependents.of(node).collect();
        let table = Arc::make_mut(&mut self.branch.obligations);
        if before.request.is_some() {
            for &waiter in readers.difference(&before.record.waiters) {
                table.attach(node, waiter);
            }
        }
        for &waiter in before.record.waiters.difference(&readers) {
            table.detach(node, waiter);
        }
        if readers.is_empty() {
            table.cancel_unread(node);
            if before.pending_refresh {
                table.update(node, |o| o.pending_refresh = false);
            }
            // Even a dirty lazy request loses its alarm on last release.
            self.touch(node);
            self.retime(node, None);
        }
        !readers.is_empty()
    }

    fn arm(&mut self, node: usize, pending_deadline: Option<crate::time::Tick>) {
        let Some(current) = self.branch.obligations.get(node) else {
            return;
        };
        let now = self.branch.clock;
        // A busy poll already has its one refresh. During backoff the
        // retry itself consumes all missed periods.
        let gate = current.gate_wake.filter(|_| {
            !current.pending_refresh && !matches!(current.record.phase, Phase::Backoff { .. })
        });
        let wake = current
            .record
            .wake(now)
            .into_iter()
            .chain(pending_deadline)
            .chain(gate)
            .min()
            .map(|wake| wake.max(now));
        self.touch(node);
        self.retime(node, wake);
    }
}
