//! Settling one evaluation outcome into the graph. Outcomes apply one at a
//! time, in a fixed order, whatever evaluated them. An async node's
//! computation makes its request, not its output: what it serves is settled
//! from its obligation instead.

use crate::graph::dependency::{pack, unpack};
use crate::graph::evaluate::{Outcome, Verdict};
use crate::graph::memo::TierTwoCache;
use crate::graph::node::{Compute, Condition, NodeId};
use crate::graph::report::SettleReport;
use crate::graph::slot::ChangeStamps;
use crate::graph::Graph;
use crate::kernel::{settle_stamps, Stamps};
use crate::time::Tick;

impl<K, V> Graph<K, V>
where
    K: Ord + Clone + Send + Sync,
    V: Clone + PartialEq + Send + Sync,
{
    /// Settles `outcome` for `node`, which leaves the dirty cone.
    pub(crate) fn apply(
        &mut self,
        node: usize,
        outcome: Outcome<K, V>,
        report: &mut SettleReport<V>,
    ) {
        report.range_checks += outcome.range_checks;
        if let Some((timing, wake)) = outcome.timing {
            self.nodes[node].timing = timing;
            self.retime(node, wake);
        }
        let mut request_changed = false;
        match outcome.verdict {
            Verdict::Clean => report.verified += 1,
            Verdict::Held { deps, closed } => {
                if let Some(deps) = deps {
                    self.relink(node, deps);
                }
                self.nodes[node].held = closed;
                report.held += 1;
            }
            Verdict::Computed {
                value,
                deps,
                memo_hit,
            } => {
                if self.obligations.get(node).is_some() {
                    request_changed = self.take_request(node, value);
                } else {
                    self.settle_output(node, value, report);
                }
                self.relink(node, deps);
                if memo_hit {
                    report.memo_hits += 1;
                } else {
                    self.remember(node);
                    report.evaluated += 1;
                }
                let slot = &mut self.nodes[node];
                slot.evaluated = true;
                slot.held = false;
            }
        }
        self.marks[node] = false;
        self.eager_marked.remove(&node);
        self.settle_waits(node);
        self.settle_async(node, request_changed, report);
    }

    /// Takes a recomputed output. An equal output is cut off: its change
    /// stamps stand, so nothing that read it re-evaluates. A change within
    /// the node's tolerance moves only the exact stamp, so exact readers see
    /// it and tolerant ones do not.
    fn settle_output(&mut self, node: usize, value: Option<V>, report: &mut SettleReport<V>) {
        let now = self.revision;
        let slot = &mut self.nodes[node];
        let equal = slot.evaluated && slot.value == value;
        let within = slot.derived().and_then(|derived| derived.within);
        let within_tolerance = !equal
            && match (within, &slot.anchor, &value) {
                (Some(within), Some(anchor), Some(value)) => within(anchor, value),
                _ => false,
            };
        let previous = Stamps {
            exact: pack(slot.stamps.exact),
            tolerant: pack(slot.stamps.tolerant),
        };
        let next = settle_stamps(previous, equal, within_tolerance, pack(now));
        slot.stamps = ChangeStamps {
            exact: unpack(next.exact),
            tolerant: unpack(next.tolerant),
        };
        if equal {
            report.cut_off += 1;
            return;
        }
        if within.is_some() && !within_tolerance {
            slot.anchor = value.clone();
        }
        slot.value = value;
        report.changed.push(NodeId::new(node));
    }

    /// Records a fresh memoized output in the Tier-2 memo. A `When` gate's
    /// read is the node's own, not its recipe's: it stays out of the entry,
    /// and a node reusing the entry records its own gate in front of it.
    fn remember(&mut self, node: usize) {
        let Some(derived) = self.nodes[node].derived() else {
            return;
        };
        let (Some(recipe), Compute::Fresh(_)) = (derived.recipe, &derived.compute) else {
            return;
        };
        if self.cache.is_none() {
            return;
        }
        let gated = matches!(derived.condition, Some(Condition::When { .. }));
        let deps = &self.nodes[node].deps;
        let reads = &deps[usize::from(gated).min(deps.len())..];
        let entry = TierTwoCache::entry(self, reads, self.nodes[node].value.clone());
        if let (Some(entry), Some(cache)) = (entry, &mut self.cache) {
            cache.insert(entry, recipe);
        }
    }

    /// Moves the node's pending wake to `wake`.
    pub(crate) fn retime(&mut self, node: usize, wake: Option<Tick>) {
        if let Some(old) = self.nodes[node].wake.take() {
            self.wakes.remove(&(old, node));
        }
        if let Some(wake) = wake {
            self.wakes.insert((wake, node));
        }
        self.nodes[node].wake = wake;
    }
}
