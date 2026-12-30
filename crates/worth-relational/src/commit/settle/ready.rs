//! Incremental ordered ready set maintained from `Stages::ready_entered` and
//! `DerivedState::departed`.
//!
//! A node enters once when it is marked or declared and leaves once when it
//! settles or its target goes. Choosing a stage seeks the producers' queues
//! instead of visiting the remaining population, so `N` distinct ranks cost
//! `O(N log N)` whether they settle one by one or, for a refined schema, through the prefix that `ranked` feeds.
mod follow;
mod history;

mod queue;
mod ranked;

use std::collections::BTreeMap;

use worth_exec::Work;
use worth_id::SchemaAspectId;
use worth_ptree::{Count, Edit, HeapNodeStore, PTree};
use worth_signal::NodeId;

use self::queue::Queue;
pub(super) use self::ranked::Ranked;
use crate::derived::wave::{order_in_target, OrderKey, Visible};
use crate::derived::{DerivedReport, DerivedState};
use crate::indexes::IndexSet;
use crate::rows::RowSpace;
use crate::schema::{Order, Schema};
use crate::Error;

pub(super) struct OrderedReady {
    entries: PTree<NodeId, (u32, OrderKey), Count, HeapNodeStore>,
    queues: BTreeMap<u32, Queue>,
    parked: BTreeMap<NodeId, Vec<(NodeId, usize)>>,
    /// Queued and parked nodes hold the same population open.
    pending: Vec<usize>,
    pub(super) busy: crate::schema::GroupSet,
    pub(super) writers: crate::commit::emissions::Writers,
    /// Refined stages draw their ready prefix from this set.
    pub(super) ranked: BTreeMap<usize, Ranked>,
    pub(super) rank_lookups: u64,
    /// Nodes and queues visited by every decision above.
    pub(super) visits: u64,
}

impl OrderedReady {
    pub(super) fn new() -> Self {
        Self {
            entries: PTree::new(HeapNodeStore::new()),
            queues: BTreeMap::new(),
            parked: BTreeMap::new(),
            pending: Vec::new(),
            busy: Default::default(),
            writers: Default::default(),
            ranked: BTreeMap::new(),
            rank_lookups: 0,
            visits: 0,
        }
    }

    pub(super) fn seed(
        &mut self,
        state: &DerivedState,
        schema: &Schema,
        rows: &RowSpace,
        sees: Option<&Visible<'_>>,
    ) -> Result<(), Error> {
        self.entries = PTree::new(HeapNodeStore::new());
        self.queues.clear();
        self.parked.clear();
        self.pending.clear();
        self.busy = Default::default();
        self.writers = Default::default();
        for roots in self.ranked.values_mut() {
            roots.clear();
        }
        self.ingest(state, schema, rows, sees, state.unsettled())
    }

    pub(super) fn ingest(
        &mut self,
        state: &DerivedState,
        schema: &Schema,
        rows: &RowSpace,
        sees: Option<&Visible<'_>>,
        nodes: impl IntoIterator<Item = NodeId>,
    ) -> Result<(), Error> {
        let preview = sees.filter(|_| schema.has_footprints() || schema.has_rank_parents());
        let mut fresh = BTreeMap::new();
        let mut places = BTreeMap::<_, Vec<_>>::new();
        for node in nodes {
            self.visits += 1;
            if self.place(node).is_some()
                || fresh.contains_key(&node)
                || state.graph.is_current(node).unwrap_or(true)
            {
                continue;
            }
            let Some(target) = state.target_of(node) else {
                continue;
            };
            let decl = schema.numbered(target.0)?;
            if let Some(sees) = preview
                && (!matches!(decl.order, Order::Unranked) || decl.fixed.is_some())
                && !sees(state.preview_root(schema, rows, node, target.1)?)?
            {
                continue;
            }
            if matches!(decl.order, Order::Ranked { .. }) && decl.fixed.is_none() {
                self.rank_lookups += 1;
                {
                    let item = state.item(schema, rows, node)?;
                    let partition = state.partition(node)?;
                    self.writers
                        .enter(rows, schema, decl, node, target.1, (item.0, partition))?;
                    self.ranked.entry(decl.group).or_default().enter(
                        node,
                        (item, partition),
                        decl.level,
                    );
                }
            }
            let order = order_in_target(schema, rows, decl, target)?;
            self.enter_group(decl.group);
            fresh.insert(node, (target.0, order));
            places.entry(target.0).or_default().push((order, node));
        }
        for (decl, places) in places {
            self.queues
                .entry(decl)
                .or_insert_with(Queue::new)
                .add(places);
        }
        let puts = fresh.into_iter().map(|(n, e)| Edit::Put(n, e));
        let Ok(entries) = std::mem::take(&mut self.entries).edit_owned(puts);
        self.entries = entries;
        Ok(())
    }

    fn enter_group(&mut self, group: usize) {
        if self.pending.len() <= group {
            self.pending.resize(group + 1, 0);
        }
        if let Some(n) = self.pending.get_mut(group) {
            *n += 1;
            self.busy.insert(group);
        }
    }

    fn leave_group(&mut self, group: usize) {
        if let Some(n) = self.pending.get_mut(group) {
            *n -= 1;
            if *n == 0 {
                self.busy.remove(group);
            }
        }
    }

    fn place(&self, node: NodeId) -> Option<(u32, OrderKey)> {
        let Ok(found) = self.entries.get(&node);
        found.map(|entry| *entry)
    }

    /// Drops those of `nodes` a publication settled or removed.
    pub(super) fn leave(&mut self, state: &DerivedState, nodes: &[NodeId]) {
        self.visits += worth_id::usize_to_u64(nodes.len());
        self.remove(
            nodes
                .iter()
                .copied()
                .filter(|&node| state.graph.is_current(node).unwrap_or(true)),
        );
    }

    fn remove(&mut self, nodes: impl Iterator<Item = NodeId>) {
        let mut removals = Vec::new();
        let mut places = BTreeMap::<_, Vec<_>>::new();
        for node in nodes {
            if let Some((decl, order)) = self.place(node) {
                self.leave_group(order.0);
                self.writers.leave(node);
                removals.push(Edit::Remove(node));
                if let Some(roots) = self.ranked.get_mut(&order.0) {
                    roots.leave(node);
                }
                places.entry(decl).or_default().push((order, node));
            }
        }
        let Ok(entries) = std::mem::take(&mut self.entries).edit_owned(removals);
        self.entries = entries;
        for (decl, places) in places {
            if let Some(queue) = self.queues.get_mut(&decl) {
                queue.remove(places);
                if queue.is_empty() {
                    self.queues.remove(&decl);
                }
            }
        }
    }

    /// Dynamic edges inside a component suspend a reader until that exact
    /// supplier has settled. Retrying the remaining suffix on every wave
    /// would examine a chain quadratically.
    pub(super) fn park(&mut self, reader: NodeId, writer: NodeId, group: usize) {
        if reader != writer {
            self.remove(std::iter::once(reader));
            self.enter_group(group);
            self.parked.entry(writer).or_default().push((reader, group));
        }
    }

    pub(super) fn release(
        &mut self,
        state: &DerivedState,
        nodes: &[NodeId],
        fresh: &mut Vec<NodeId>,
    ) {
        for &n in nodes {
            if state.graph.is_current(n).unwrap_or(true)
                && let Some(readers) = self.parked.remove(&n)
            {
                for (node, group) in readers {
                    self.leave_group(group);
                    fresh.push(node);
                }
            }
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.entries.is_empty() && self.parked.is_empty()
    }

    /// A successful sibling can leave an entire cycle suspended. Only
    /// inspect the wait chains on a stalled frontier. A chain ending at
    /// an unparked supplier may still be waiting for a name boundary.
    pub(super) fn parked_cycle(&self) -> Option<NodeId> {
        let mut waits: BTreeMap<_, _> = self
            .parked
            .iter()
            .flat_map(|(&writer, readers)| readers.iter().map(move |&(reader, _)| (reader, writer)))
            .collect();
        while let Some((&start, _)) = waits.first_key_value() {
            let mut path = std::collections::BTreeSet::new();
            let mut node = start;
            while let Some(next) = waits.remove(&node) {
                path.insert(node);
                node = next;
            }
            if path.contains(&node) {
                return Some(node);
            }
        }
        None
    }

    /// Publication has already advanced the candidate and its managed indexes.
    /// Name pools survive a writer's final callback, even on an empty result.
    pub(super) fn frontier(
        &mut self,
        schema: &Schema,
        unfinished: impl Iterator<Item = SchemaAspectId>,
        history: bool,
    ) -> Result<Frontier, Error> {
        let mut busy = self.busy.clone();
        for output in unfinished {
            if let Some((_, d)) = schema.producer(output) {
                busy.insert(d.group);
            }
        }
        let mut wave = Frontier::default();
        let mut minimum = BTreeMap::new();
        let mut projecting = std::collections::BTreeSet::new();
        for (&number, q) in &self.queues {
            self.visits += 1;
            let d = schema.numbered(number)?;
            if !schema.opens(d.group, &busy) {
                continue;
            }
            if !history && matches!(d.order, Order::Ranked { .. }) && d.fixed.is_none() {
                wave.ranked.insert(d.group);
                continue;
            }
            if !history && (d.fixed.is_some() || d.rank_input().is_some()) {
                projecting.insert(d.group);
            }
            if let Some(first) = q.first_from((0, 0, 0, 0)) {
                let at = minimum.entry(d.group).or_insert(first);
                *at = (*at).min(first);
            }
        }
        for (&number, q) in &self.queues {
            let d = schema.numbered(number)?;
            let Some(&first) = minimum.get(&d.group) else {
                continue;
            };
            if history || !matches!(d.order, Order::Ranked { .. }) || d.fixed.is_some() {
                q.at(first, &mut wave.nodes);
            }
        }
        wave.ranked.retain(|group| !projecting.contains(group));
        self.visits += worth_id::usize_to_u64(wave.nodes.len());
        Ok(wave)
    }

    pub(super) fn canonical(&self, state: &DerivedState, nodes: &mut Vec<NodeId>) {
        nodes.sort_unstable_by_key(|&node| {
            (
                self.place(node).map(|(_, order)| order),
                state.target_of(node).map(|t| (t.1, t)),
            )
        });
        nodes.dedup();
    }
}

#[derive(Default)]
pub(super) struct Frontier {
    pub(super) nodes: Vec<NodeId>,
    pub(super) ranked: std::collections::BTreeSet<usize>,
}
