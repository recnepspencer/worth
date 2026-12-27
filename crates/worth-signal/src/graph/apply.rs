//! Settling one evaluation outcome into the graph. Outcomes apply one at a
//! time, in a fixed order, whatever evaluated them. An async node's
//! computation makes its request, not its output: what it serves is settled
//! from its obligation instead. Checked scheduling can refuse before the journal commits.
//!
//! Applying is where change is pushed: only an output whose stamps move
//! past early cutoff puts its dirty readers on the frontier. A reader no
//! change reaches is never evaluated; settlement sweeps its mark.

use worth_id::Stamp;
use worth_ptree::RegionLaw;

use crate::graph::bounds::{GraphKey, GraphRow, GraphStore, GraphValue};
use crate::graph::branch::Scratch;
use crate::graph::dependency::{pack, unpack, Dep};
use crate::graph::edges::replace_reads;
use crate::graph::evaluate::{Hold, Outcome, Verdict};
use crate::graph::hot::{ChangeStamps, Hot};
use crate::graph::node::NodeId;
use crate::graph::obligation::Event;
use crate::graph::regions::CrossingEvidence;
use crate::graph::report::SettleReport;
use crate::graph::slot::Slot;
use crate::graph::Graph;
use crate::kernel::{settle_stamps, Stamps};
use crate::time::Tick;

impl<K: GraphKey, V: GraphValue, R: GraphRow, N: GraphStore<K, R>, G: RegionLaw>
    Graph<K, V, R, N, G>
{
    /// Settles `outcome` for `node`, which leaves the dirty cone. A node
    /// being settled is live, so each slot lookup below finds it.
    pub(crate) fn apply(
        &mut self,
        node: usize,
        outcome: Outcome<K, V, G>,
        report: &mut SettleReport<V>,
    ) -> Result<(), crate::StoreFault<N::Error>> {
        self.touch(node);
        let withheld = self
            .branch
            .slots
            .get(node)
            .is_some_and(|slot| slot.withheld());
        report.range_checks += outcome.range_checks;
        if let Some((timing, wake)) = outcome.timing {
            if let Some(slot) = self.branch.slots.get_mut(node) {
                slot.gates().timing = timing;
            }
            if self.branch.obligations.get(node).is_some() {
                std::sync::Arc::make_mut(&mut self.branch.obligations)
                    .update(node, |o| o.gate_wake = wake);
            } else {
                self.retime(node, wake);
            }
        }
        let mut request_changed = false;
        let mut poll = false;
        let computed = matches!(outcome.verdict, Verdict::Computed { .. });
        self.track_demand(node);
        match outcome.verdict {
            Verdict::Clean(deps) => {
                if let Some(deps) = deps
                    && let Some(slot) = self.branch.slots.get_mut(node)
                {
                    replace_reads(slot, &mut self.branch.scratch, node, deps);
                }
                report.verified += 1;
            }
            Verdict::Held { deps, hold } => {
                request_changed = self.apply_hold(node, hold, deps, withheld, report)?;
                report.held += 1;
            }
            Verdict::Computed {
                value,
                deps,
                refresh,
                inherited_hold,
            } => {
                poll = refresh;
                let output = match self.branch.obligations.get(node) {
                    Some(_) => {
                        request_changed = self.take_request(node, value);
                        None
                    }
                    None => Some(value),
                };
                report.evaluated += 1;
                self.reindex_reads(node, &deps.targets);
                if let Some(value) = output {
                    if self
                        .schema
                        .derived(node)
                        .is_some_and(|d| matches!(d.compute, super::node::Compute::History(_)))
                        && let Some(slot) = self.branch.slots.get_mut(node)
                    {
                        slot.update_history(value.is_some());
                    }
                    self.publish(node, value, withheld != inherited_hold, report);
                }
                let branch = &mut self.branch;
                if let Some(slot) = branch.slots.get_mut(node) {
                    replace_reads(slot, &mut branch.scratch, node, deps);
                    slot.evaluated = true;
                    slot.held = inherited_hold;
                    slot.recompute = false;
                }
            }
        }
        self.branch.marks.set(node, false);
        self.branch.eager_marked.remove(&node);
        self.set_forwarded(node, false);
        self.track_demand(node);
        self.settle_async(node, request_changed, poll, report)?;
        // A held candidate still owes its crossing to a later output.
        if computed && let Some(slot) = self.branch.slots.get_mut(node) {
            CrossingEvidence::discharge(&mut slot.crossings);
        }
        Ok(())
    }

    /// Observe the candidate without publishing it. Only a closed gate or
    /// unavailable input withdraws the request and its stale result.
    fn apply_hold(
        &mut self,
        node: usize,
        hold: Hold,
        deps: Option<super::recorded::Recorded<K, G>>,
        withheld: bool,
        report: &mut SettleReport<V>,
    ) -> Result<bool, crate::StoreFault<N::Error>> {
        let mut request_changed = false;
        match hold {
            Hold::Closed | Hold::Withdraw => request_changed = self.take_request(node, None),
            Hold::Defer
                if self
                    .branch
                    .obligations
                    .get(node)
                    .is_some_and(|o| o.request.is_some()) =>
            {
                std::sync::Arc::make_mut(&mut self.branch.obligations).step(
                    node,
                    Event::Defer,
                    self.branch.clock,
                )?;
            }
            Hold::Unchanged | Hold::Inherited | Hold::Defer => {}
        }
        if let Some(deps) = deps {
            self.reindex_reads(node, &deps.targets);
            if let Some(slot) = self.branch.slots.get_mut(node) {
                replace_reads(slot, &mut self.branch.scratch, node, deps);
                slot.evaluated = !matches!(hold, Hold::Closed);
            }
        }
        // The gate took the change in: held back, or pending.
        if let Some(slot) = self.branch.slots.get_mut(node) {
            if !matches!(hold, Hold::Unchanged) {
                slot.held = matches!(hold, Hold::Closed | Hold::Inherited);
            }
            slot.recompute = false;
        }
        // Invalidate serving and producer reads on withdrawal.
        // Ordinary get() retains the last published value.
        if !withheld
            && self.branch.obligations.get(node).is_none()
            && let Some(slot) = self.branch.slots.get(node)
            && slot.withheld()
            && slot.value.is_some()
        {
            self.publish(node, slot.value.clone(), true, report);
        }
        Ok(request_changed)
    }

    /// All three modes share output equality and tolerance. Availability
    /// is exact even if the value on either side is equal.
    pub(super) fn publish(
        &mut self,
        node: usize,
        value: Option<V>,
        availability_changed: bool,
        report: &mut SettleReport<V>,
    ) {
        let change = Change {
            node,
            now: self.branch.revision,
            within: self.schema.derived(node).and_then(|derived| derived.within),
            availability_changed,
        };
        let branch = &mut self.branch;
        if let (Some(slot), Some(hot)) = (branch.slots.get_mut(node), branch.hot.get_mut(node)) {
            let before = hot.stamps;
            if let Some(beyond) = change.settle(slot, hot, &mut branch.scratch, value, report) {
                let ambiguous = branch.hydrated.moved_within(change.now);
                hot.ambiguous.exact = ambiguous;
                if beyond {
                    hot.ambiguous.tolerant = ambiguous;
                }
                CrossingEvidence::publish(&mut slot.crossings);
                self.push_moved(
                    node,
                    Restamped {
                        exact: before.exact == change.now,
                        tolerant: beyond && before.tolerant == change.now,
                    },
                );
            }
        }
    }

    /// Puts every dirty reader of `node`, whose output just moved, on the
    /// frontier. A stamp the change was due to move but that had already
    /// moved at this revision (a producer declared between commits) stays
    /// put, so each reader reading through that stamp, exactly or within
    /// tolerance, is owed a recomputation rather than trusting the stamp it
    /// saw. A reader the recomputation leaves equal is cut off as usual.
    pub(super) fn push_moved(&mut self, node: usize, restamped: Restamped) {
        let from = self.branch.frontier.len();
        self.push_dependents(node);
        if !restamped.exact && !restamped.tolerant {
            return;
        }
        let mut at = from;
        while let Some(&reader) = self.branch.frontier.since(at).first() {
            at += 1;
            let owed = self.branch.slots.get(reader).is_some_and(|slot| {
                slot.deps.targets.iter().enumerate().any(|(at, dep)| {
                    if at == 0 && self.read_role(reader, at) == super::ReadRole::Predicate {
                        return false;
                    }
                    matches!(dep, Dep::Node { node: upstream, tolerant, .. }
                        if *upstream == node
                            && if *tolerant { restamped.tolerant } else { restamped.exact })
                })
            });
            if owed {
                self.touch(reader);
                if let Some(slot) = self.branch.slots.get_mut(reader) {
                    slot.recompute = true;
                }
            }
        }
    }

    /// Puts every dirty reader of `node` on the frontier. A dirty node's
    /// readers are all dirty, so this pushes each reader once.
    pub(super) fn push_dependents(&mut self, node: usize) {
        let branch = &mut self.branch;
        for reader in branch.dependents.of(node) {
            if branch.marks[reader] {
                branch.frontier.push(reader);
            }
        }
    }

    /// Moves the node's pending wake to `wake`. Only live nodes are
    /// retimed, so the slot is always found.
    pub(crate) fn retime(&mut self, node: usize, wake: Option<Tick>) {
        let Some(slot) = self.branch.slots.get_mut(node) else {
            return;
        };
        if slot.wake() == wake {
            return;
        }
        let old = std::mem::replace(&mut slot.gates().wake, wake);
        if let Some(old) = old {
            self.branch.wakes.remove((old, node));
        }
        if let Some(wake) = wake {
            self.branch.wakes.insert((wake, node));
        }
    }
}

/// Which change stamps an output change was due to move that had already
/// moved at this revision, so could not.
#[derive(Clone, Copy)]
pub(super) struct Restamped {
    pub(super) exact: bool,
    pub(super) tolerant: bool,
}

/// A recomputed output of `node` arriving at revision `now`.
struct Change<V> {
    node: usize,
    now: Stamp,
    within: Option<fn(&V, &V) -> bool>,
    availability_changed: bool,
}

impl<V: Clone + PartialEq> Change<V> {
    /// Takes the output into `slot` and its stamps into `hot`; `None` if the
    /// output did not move, else whether it moved beyond the node's
    /// tolerance. An equal output is cut off: its change stamps stand,
    /// so nothing that read it re-evaluates. A change within the node's
    /// tolerance moves only the exact stamp, so exact readers see it and
    /// tolerant ones do not.
    fn settle<K, G: RegionLaw>(
        &self,
        slot: &mut Slot<K, V, G>,
        hot: &mut Hot,
        journal: &mut Scratch<K, V, G>,
        value: Option<V>,
        report: &mut SettleReport<V>,
    ) -> Option<bool> {
        let equal = !self.availability_changed && slot.evaluated && slot.value == value;
        let within_tolerance = !equal
            && !self.availability_changed
            && match (self.within, slot.anchor(), &value) {
                (Some(within), Some(anchor), Some(value)) => within(anchor, value),
                _ => false,
            };
        let previous = Stamps {
            exact: pack(hot.stamps.exact),
            tolerant: pack(hot.stamps.tolerant),
        };
        let next = settle_stamps(previous, equal, within_tolerance, pack(self.now));
        hot.stamps = ChangeStamps {
            exact: unpack(next.exact),
            tolerant: unpack(next.tolerant),
        };
        if equal {
            report.cut_off.push(NodeId::new(self.node, slot.generation));
            return None;
        }
        if self.within.is_some() && !within_tolerance {
            let old = std::mem::replace(&mut slot.gates().anchor, value.clone());
            if journal.journaling {
                journal.keep_anchor(self.node, old);
            }
        }
        let old = std::mem::replace(&mut slot.value, value);
        if journal.journaling {
            journal.keep_value(self.node, old);
        }
        report.changed.push(NodeId::new(self.node, slot.generation));
        Some(!within_tolerance)
    }
}
