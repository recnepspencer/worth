//! The pending ranked roots of a refined schema, maintained by the edits
//! that maintain the ready set. The prefix visits only the roots `touched`
//! since it last looked, never every root still pending.
use std::collections::{BTreeMap, BTreeSet};

use worth_signal::NodeId;

use crate::derived::wave::Item;

#[derive(Clone)]
struct Root {
    partition: u64,
    nodes: BTreeSet<(u16, NodeId)>,
}

#[derive(Clone, Default)]
pub(in crate::commit::settle) struct Ranked {
    nodes: BTreeMap<NodeId, (Item, u16)>,
    roots: BTreeMap<Item, Root>,
    touched: BTreeSet<Item>,
}

impl Ranked {
    /// Forgets every root before the ready set is rebuilt.
    pub(super) fn clear(&mut self) {
        self.nodes.clear();
        self.touched
            .extend(std::mem::take(&mut self.roots).into_keys());
    }

    /// Adds `node`, which settles `stage` of `item` or of a row it emitted.
    pub(super) fn enter(&mut self, node: NodeId, (item, partition): (Item, u64), stage: u16) {
        self.nodes.insert(node, (item, stage));
        let root = self.roots.entry(item).or_insert_with(|| Root {
            partition,
            nodes: BTreeSet::new(),
        });
        root.nodes.insert((stage, node));
        self.touched.insert(item);
    }

    pub(super) fn leave(&mut self, node: NodeId) {
        let Some((item, stage)) = self.nodes.remove(&node) else {
            return;
        };
        if let Some(root) = self.roots.get_mut(&item) {
            root.nodes.remove(&(stage, node));
            if root.nodes.is_empty() {
                self.roots.remove(&item);
            }
        }
        self.touched.insert(item);
    }

    /// The partition of `item` and its earliest pending stage.
    pub(in crate::commit::settle) fn first(&self, item: Item) -> Option<(u64, u16)> {
        let root = self.roots.get(&item)?;
        let (stage, _) = root.nodes.first()?;
        Some((root.partition, *stage))
    }

    pub(in crate::commit::settle) fn at(
        &self,
        item: Item,
        stage: u16,
    ) -> impl Iterator<Item = NodeId> + '_ {
        let nodes = self.roots.get(&item).into_iter().flat_map(|r| &r.nodes);
        nodes
            .skip_while(move |(at, _)| *at < stage)
            .take_while(move |(at, _)| *at == stage)
            .map(|(_, node)| *node)
    }

    pub(in crate::commit::settle) fn items(&self) -> impl Iterator<Item = (Item, u64)> + '_ {
        self.roots.iter().map(|(&item, r)| (item, r.partition))
    }
    pub(in crate::commit::settle) fn changed(&self) -> impl Iterator<Item = Item> + '_ {
        self.touched.iter().copied()
    }
    /// The roots whose pending nodes changed since the last call.
    pub(in crate::commit::settle) fn take_touched(&mut self) -> BTreeSet<Item> {
        std::mem::take(&mut self.touched)
    }
}
