//! Settling one evaluation outcome into the graph. Outcomes apply one at a
//! time, in a fixed order, whatever evaluated them. An async node's
//! computation makes its request, not its output: what it serves is settled
//! from its obligation instead. Applying reads no row, so it cannot fail.

use worth_id::Stamp;
use worth_ptree::{CountAndMaxStamp, NodeStore, Stamped};

use crate::graph::branch::Scratch;
use crate::graph::dependency::{pack, unpack};
use crate::graph::edges::replace_reads;
use crate::graph::evaluate::{Outcome, Verdict};
use crate::graph::memo::Entry;
use crate::graph::node::NodeId;
use crate::graph::report::SettleReport;
use crate::graph::slot::{ChangeStamps, Slot};
use crate::graph::Graph;
use crate::kernel::{settle_stamps, Stamps};
use crate::time::Tick;

impl<K, V, R, N> Graph<K, V, R, N>
where
    K: Ord + Clone + Send + Sync,
    V: Clone + PartialEq + Send + Sync,
    R: Stamped + Clone + PartialEq + Send + Sync,
    N: NodeStore<K, R, CountAndMaxStamp, Handle: Send + Sync, Error: Send> + Clone + Send + Sync,
{
    /// Settles `outcome` for `node`, which leaves the dirty cone. A node
    /// being settled is live, so each slot lookup below finds it.
    pub(crate) fn apply(
        &mut self,
        node: usize,
        outcome: Outcome<K, V, R>,
        report: &mut SettleReport<V>,
    ) {
        self.touch(node);
        report.range_checks += outcome.range_checks;
        if let Some((timing, wake)) = outcome.timing {
            if let Some(slot) = self.branch.slots.get_mut(node) {
                slot.timing = timing;
            }
            self.retime(node, wake);
        }
        let mut request_changed = false;
        match outcome.verdict {
            Verdict::Clean => report.verified += 1,
            Verdict::Held { deps, closed } => {
                if let Some(deps) = deps {
                    self.relink(node, deps);
                }
                if let Some(slot) = self.branch.slots.get_mut(node) {
                    slot.held = closed;
                }
                report.held += 1;
            }
            Verdict::Computed {
                value,
                deps,
                memo_hit,
                memo,
            } => {
                let output = match self.branch.obligations.get(node) {
                    Some(_) => {
                        request_changed = self.take_request(node, value);
                        None
                    }
                    None => Some(value),
                };
                if memo_hit {
                    report.memo_hits += 1;
                } else {
                    self.remember(node, memo);
                    report.evaluated += 1;
                }
                self.reindex_reads(node, &deps);
                let change = Change {
                    node,
                    now: self.branch.revision,
                    within: self.schema.derived(node).and_then(|derived| derived.within),
                };
                let branch = &mut self.branch;
                if let Some(slot) = branch.slots.get_mut(node) {
                    if let Some(value) = output {
                        change.settle(slot, &mut branch.scratch, value, report);
                    }
                    replace_reads(slot, &mut branch.scratch, node, deps);
                    slot.evaluated = true;
                    slot.held = false;
                }
            }
        }
        self.branch.marks.set(node, false);
        self.branch.eager_marked.remove(&node);
        self.settle_waits(node);
        self.settle_async(node, request_changed, report);
    }

    /// Records the Tier-2 entry a fresh, memoized evaluation of `node` made.
    fn remember(&mut self, node: usize, memo: Option<Entry<K, V, R>>) {
        let recipe = self.schema.derived(node).and_then(|derived| derived.recipe);
        if let (Some(entry), Some(recipe), Some(cache)) = (memo, recipe, &mut self.branch.cache) {
            cache.insert(entry, recipe);
        }
    }

    /// Moves the node's pending wake to `wake`. Only live nodes are
    /// retimed, so the slot is always found.
    pub(crate) fn retime(&mut self, node: usize, wake: Option<Tick>) {
        let Some(slot) = self.branch.slots.get_mut(node) else {
            return;
        };
        let old = std::mem::replace(&mut slot.wake, wake);
        if let Some(old) = old {
            self.branch.wakes.remove((old, node));
        }
        if let Some(wake) = wake {
            self.branch.wakes.insert((wake, node));
        }
    }
}

/// A recomputed output of `node` arriving at revision `now`.
struct Change<V> {
    node: usize,
    now: Stamp,
    within: Option<fn(&V, &V) -> bool>,
}

impl<V: Clone + PartialEq> Change<V> {
    /// Takes the output into `slot`. An equal output is cut off: its change
    /// stamps stand, so nothing that read it re-evaluates. A change within
    /// the node's tolerance moves only the exact stamp, so exact readers see
    /// it and tolerant ones do not.
    fn settle<K>(
        &self,
        slot: &mut Slot<K, V>,
        journal: &mut Scratch<K, V>,
        value: Option<V>,
        report: &mut SettleReport<V>,
    ) {
        let equal = slot.evaluated && slot.value == value;
        let within_tolerance = !equal
            && match (self.within, &slot.anchor, &value) {
                (Some(within), Some(anchor), Some(value)) => within(anchor, value),
                _ => false,
            };
        let previous = Stamps {
            exact: pack(slot.stamps.exact),
            tolerant: pack(slot.stamps.tolerant),
        };
        let next = settle_stamps(previous, equal, within_tolerance, pack(self.now));
        slot.stamps = ChangeStamps {
            exact: unpack(next.exact),
            tolerant: unpack(next.tolerant),
        };
        if equal {
            report.cut_off += 1;
            return;
        }
        if self.within.is_some() && !within_tolerance {
            let old = std::mem::replace(&mut slot.anchor, value.clone());
            if journal.journaling {
                journal.keep_anchor(self.node, old);
            }
        }
        let old = std::mem::replace(&mut slot.value, value);
        if journal.journaling {
            journal.keep_value(self.node, old);
        }
        report.changed.push(NodeId::new(self.node, slot.generation));
    }
}
