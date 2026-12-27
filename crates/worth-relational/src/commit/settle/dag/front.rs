//! The contiguous ready prefix of each partition, kept across dispatches.
//! A dispatch visits the roots that entered, left or changed stage since the
//! last one, their partitions, and the nodes it picks.
use super::waits::Waits;
use super::{Dag, Error, Item, NodeId, Schema};
use crate::commit::settle::ready::Ranked;
use crate::derived::DerivedState;
use crate::rows::NO_ITEM;
use std::collections::{BTreeMap, BTreeSet};

const LEAST: Item = (0, NO_ITEM);

/// The partitions to place again, and whether a new root needs a new plan.
pub(super) struct Moved {
    pub(super) partitions: BTreeSet<u64>,
    pub(super) replan: bool,
}

// Authored inputs are fixed throughout settlement. As long as the
// pending set only shrinks, peel completed roots from the original
// graph instead of re-projecting and intersecting the remaining suffix.
// A newly woken rank can turn a clean bridge into a writer or extend
// the partition's search bound. Rebuild reachability in that case.
#[derive(Default)]
pub(super) struct Front {
    pub(super) dag: Dag,
    /// The roots planned in `dag`.
    pub(super) roots: BTreeMap<Item, u64>,
    /// Each pending root's partition and earliest pending stage. A root that
    /// waits only for names counts: it bounds none but later ranks, which
    /// wait for the same names.
    pub(super) pending: BTreeMap<Item, (u64, u16)>,
    /// The same roots as `(partition, stage, root)`.
    layers: BTreeSet<(u64, u16, Item)>,
    waits: Waits,
    /// The rank of the first blocked root in a partition that has one.
    limits: BTreeMap<u64, u64>,
    /// `(stage, rank, partition)` of the first root at each stage of each
    /// partition's prefix, and the same by partition.
    firsts: BTreeSet<(u16, u64, u64)>,
    placed: BTreeMap<u64, Vec<(u16, u64)>>,
    pub(super) visits: u64,
}

impl Front {
    /// Whether `item` was pending in the prefix when it was last chosen.
    pub(super) fn admits(&self, item: Item) -> bool {
        let root = self.pending.get(&item);
        root.is_some_and(|&(partition, _)| self.below(partition, item))
    }

    fn below(&self, partition: u64, item: Item) -> bool {
        self.limits
            .get(&partition)
            .is_none_or(|&limit| item.0 < limit)
    }

    /// Takes up the pending roots that changed since the last dispatch.
    pub(super) fn follow(&mut self, schema: &Schema, ranked: &mut Ranked) -> Result<Moved, Error> {
        let mut moved = Moved {
            partitions: BTreeSet::new(),
            replan: false,
        };
        let mut chains = BTreeMap::new();
        let mut departed = Vec::new();
        for item in ranked.take_touched() {
            self.visits += 1;
            let now = ranked.first(item);
            let was = self.pending.remove(&item);
            self.pending.extend(now.map(|first| (item, first)));
            if was == now {
                continue;
            }
            if let Some((partition, stage)) = was {
                self.layers.remove(&(partition, stage, item));
                moved.partitions.insert(partition);
            }
            if let Some((partition, stage)) = now {
                self.layers.insert((partition, stage, item));
                moved.partitions.insert(partition);
            }
            let (left, entered) = (was.map(|first| first.0), now.map(|first| first.0));
            if left == entered {
                continue;
            }
            if let Some(partition) = left {
                self.waits.leave(item, partition);
            }
            // Authored-only schemas bypass this pass in Publication::dag.
            // A single-stage owner in a mixed schema likewise needs only
            // its ordinary Kahn frontier, even if its keys form long chains.
            let table = item.1.table();
            let chain = *chains
                .entry(table)
                .or_insert_with(|| schema.cross_stage_owner(table));
            if let Some(partition) = entered {
                let pending = &self.pending;
                (self.waits).enter(item, partition, |other| pending.contains_key(other));
                if chain {
                    moved.replan |= self.roots.insert(item, partition) != Some(partition);
                }
            } else if self.roots.remove(&item).is_some()
                && schema.prerequisite_stage(table).is_some()
            {
                departed.push(item);
            }
        }
        if !moved.replan {
            for item in departed {
                self.dag.release(item)?;
            }
        }
        Ok(moved)
    }

    /// Bounds the prefix by edges no declared prerequisite foresaw.
    pub(super) fn wait(&mut self, edges: Vec<(Item, Item)>, partitions: &mut BTreeSet<u64>) {
        for edge in edges {
            self.visits += 1;
            let reader = self.pending.get(&edge.1);
            let both = self.pending.get(&edge.0).filter(|_| reader.is_some());
            let partition = both.map(|first| first.0);
            partitions.extend(partition);
            self.waits.add(edge, partition);
        }
    }

    /// Bounds the prefix of `partition` again and finds the first root of
    /// each stage in it.
    pub(super) fn place(&mut self, partition: u64) {
        for (stage, rank) in self.placed.remove(&partition).unwrap_or_default() {
            self.firsts.remove(&(stage, rank, partition));
        }
        let limits = [self.dag.limit(partition), self.waits.limit(partition)];
        match limits.into_iter().flatten().min() {
            Some(limit) => self.limits.insert(partition, limit),
            None => self.limits.remove(&partition),
        };
        let (mut placed, mut from) = (Vec::new(), Some(0));
        while let Some(at) = from
            && let Some(&(home, stage, item)) = self.layers.range((partition, at, LEAST)..).next()
            && home == partition
        {
            self.visits += 1;
            if self.below(partition, item) {
                self.firsts.insert((stage, item.0, partition));
                placed.push((stage, item.0));
            }
            from = stage.checked_add(1);
        }
        if !placed.is_empty() {
            self.placed.insert(partition, placed);
        }
    }

    /// The earliest stage some root of a prefix may run, and its nodes.
    pub(super) fn choose(
        &mut self,
        state: &DerivedState,
        ranked: &Ranked,
    ) -> Option<(u16, Vec<NodeId>)> {
        let mut visits = 0;
        let mut from = Some(0);
        let stage = loop {
            visits += 1;
            let &(stage, rank, _) = self.firsts.range((from?, 0, 0)..).next()?;
            if !state.holds((1, rank, stage)) {
                break stage;
            }
            from = stage.checked_add(1);
        };
        // A hold closes every later rank of its stage.
        let runs = |rank| !state.holds((1, rank, stage));
        let mut nodes = Vec::new();
        let firsts = self.firsts.range((stage, 0, 0)..);
        for &(_, _, partition) in firsts.take_while(|first| first.0 == stage && runs(first.1)) {
            let layer = self.layers.range((partition, stage, LEAST)..);
            for &(_, _, item) in layer.take_while(|&&(home, at, item)| {
                (home, at) == (partition, stage) && self.below(partition, item) && runs(item.0)
            }) {
                nodes.extend(ranked.at(item, stage));
            }
        }
        self.visits += visits + worth_id::usize_to_u64(nodes.len());
        Some((stage, nodes))
    }
}
