//! Incremental ordered ready set maintained from `Stages::ready_entered` and
//! `DerivedState::departed`.
//!
//! A node enters once when it is marked or declared and leaves once when it
//! settles or its target goes. Choosing a stage seeks the producers' queues
//! instead of visiting the remaining population, so `N` distinct ranks cost
//! `O(N log N)` whether they settle one by one or in speculative chains.
mod queue;
mod window;

use std::collections::{BTreeMap, BTreeSet};

use worth_exec::Work;
use worth_id::{EntityId, SchemaAspectId};
use worth_ptree::{Count, HeapNodeStore, PTree};
use worth_signal::NodeId;

pub(in crate::commit) use self::queue::after;
use self::queue::Queue;
use crate::derived::wave::{is_scalar, order_in_target, Dispatch, OrderKey, Visible};
use crate::derived::{DerivedReport, DerivedState};
use crate::indexes::IndexSet;
use crate::rows::RowSpace;
use crate::schema::{Order, Schema};
use crate::Error;

pub(super) const FIRST: OrderKey = (0, 0, 0);
pub(super) struct RankSlot {
    pub(super) order: OrderKey,
    pub(super) nodes: Vec<NodeId>,
}

pub(super) enum NextStage {
    Settled(Vec<NodeId>),
    Dag(Vec<NodeId>),
    Speculate(Vec<RankSlot>),
    Withheld,
    Idle,
}

#[derive(Clone)]
pub(super) struct OrderedReady {
    entries: PTree<NodeId, (u32, OrderKey), Count, HeapNodeStore>,
    queues: BTreeMap<u32, Queue>,
    pub(super) rank_lookups: u64,
    /// Nodes and queues visited by every decision above.
    pub(super) visits: u64,
}

impl OrderedReady {
    pub(super) fn new() -> Self {
        Self {
            entries: PTree::new(HeapNodeStore::new()),
            queues: BTreeMap::new(),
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
        let preview = sees.filter(|_| schema.has_footprints());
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
            self.rank_lookups += u64::from(matches!(decl.order, Order::Ranked { .. }));
            let order = order_in_target(schema, rows, decl, target)?;
            fresh.insert(node, (target.0, order));
            places.entry(target.0).or_default().push((order, node));
        }
        for (decl, places) in places {
            self.queues
                .entry(decl)
                .or_insert_with(Queue::new)
                .add(places);
        }
        let puts = fresh.into_iter().map(|(n, e)| worth_ptree::Edit::Put(n, e));
        let Ok(entries) = self.entries.edit_batch(puts);
        self.entries = entries;
        Ok(())
    }

    fn place(&self, node: NodeId) -> Option<(u32, OrderKey)> {
        let Ok(found) = self.entries.get(&node);
        found.map(|entry| *entry)
    }

    /// Drops those of `nodes` a publication settled or removed.
    pub(super) fn leave(&mut self, state: &DerivedState, nodes: &[NodeId]) {
        for &node in nodes {
            self.visits += 1;
            if !state.graph.is_current(node).unwrap_or(true) {
                continue;
            }
            if let Some((decl, order)) = self.place(node) {
                let Ok(entries) = self.entries.remove(&node);
                self.entries = entries;
                if let Some(queue) = self.queues.get_mut(&decl) {
                    queue.remove(order, node);
                    if queue.is_empty() {
                        self.queues.remove(&decl);
                    }
                }
            }
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Build name-boundary holds from each producer's own queue.
    pub(super) fn hold_after(
        &mut self,
        state: &mut DerivedState,
        schema: &Schema,
        unnamed: impl IntoIterator<Item = (SchemaAspectId, EntityId, u64)>,
    ) -> Result<bool, Error> {
        state.release_hold();
        if !schema.names_emissions() {
            return Ok(false);
        }
        let mut levels = Vec::new();
        for (&number, queue) in &self.queues {
            let decl = schema.numbered(number)?;
            let ranked = matches!(decl.order, Order::Ranked { .. });
            let blocks = !decl.emits.is_empty() && !(schema.refined() && ranked);
            let mut at = queue.first_from(FIRST);
            while let Some(first) = at {
                self.visits += 1;
                levels.push((first, queue));
                if blocks {
                    state.hold_lower(first);
                }
                // The producer's later stages: its keyed children by depth.
                let later = (first.0, first.1, first.2.saturating_add(1));
                at = (!ranked).then(|| queue.first_from(later)).flatten();
            }
        }
        state.hold_unnamed(schema, unnamed)?;
        let mut held = None::<OrderKey>;
        for (first, queue) in levels {
            self.visits += 1;
            let Some(limit) = state.hold_limit(first) else {
                continue;
            };
            let from = after(limit).map(|next| next.max(first));
            let key = from
                .and_then(|from| queue.first_from(from))
                .filter(|key| (key.0, key.2) == (first.0, first.2));
            held = held.into_iter().chain(key).min();
        }
        Ok(state.hold_from(held))
    }

    /// The producers that wait for no unsettled output.
    fn dispatchable(&self, schema: &Schema) -> Result<Vec<&Queue>, Error> {
        let mut unsettled = BTreeSet::new();
        for &decl in self.queues.keys() {
            unsettled.insert(schema.numbered(decl)?.output());
        }
        let mut ready = Vec::new();
        for (&decl, queue) in &self.queues {
            if schema.numbered(decl)?.awaits().is_disjoint(&unsettled) {
                ready.push(queue);
            }
        }
        Ok(ready)
    }

    /// The first dispatchable order at or after `from` that no unsettled
    /// name blocks, with its nodes.
    pub(super) fn next_ready(
        &mut self,
        state: &DerivedState,
        schema: &Schema,
        mut from: OrderKey,
    ) -> Result<Option<(OrderKey, Vec<NodeId>)>, Error> {
        let ready = self.dispatchable(schema)?;
        let mut visits = worth_id::usize_to_u64(self.queues.len());
        let mut nodes = Vec::new();
        let found = loop {
            visits += worth_id::usize_to_u64(ready.len());
            let Some(order) = ready.iter().filter_map(|q| q.first_from(from)).min() else {
                break None;
            };
            if !state.holds_blocked(order) {
                ready.iter().for_each(|queue| queue.at(order, &mut nodes));
                nodes.sort_unstable();
                visits += worth_id::usize_to_u64(nodes.len());
                break Some((order, nodes));
            }
            // Past the first hold only unranked scalars may still run.
            let next = match order.0 {
                0..=3 if state.hold_closes(order) => Some((4, 0, 0)),
                5 if state.hold_closes(order) => Some((6, 0, 0)),
                _ => after(order),
            };
            let Some(next) = next else { break None };
            from = next;
        };
        self.visits += visits;
        Ok(found)
    }

    /// The next stage a chain at `rank` may run, itself or a prerequisite.
    pub(super) fn next_for_rank(
        &mut self,
        state: &DerivedState,
        schema: &Schema,
        rank: u64,
    ) -> Result<Option<(OrderKey, Vec<NodeId>)>, Error> {
        let next = self.next_ready(state, schema, FIRST)?;
        Ok(next.filter(|(order, _)| *order <= (1, rank, u16::MAX)))
    }

    /// Select and settle the next stage from the incremental ready set.
    pub(super) fn next_stage(
        &mut self,
        state: &mut DerivedState,
        schema: &Schema,
        roots: (&RowSpace, &IndexSet),
        work: &Work,
        report: &mut DerivedReport,
        (first_blocked, dispatch): (bool, Dispatch<'_>),
    ) -> Result<NextStage, Error> {
        if self.is_empty() {
            return Ok(
                if state.has_unsettled() && matches!(dispatch, Dispatch::Preview(Some(_))) {
                    NextStage::Withheld
                } else {
                    NextStage::Idle
                },
            );
        }
        if schema.has_footprints() {
            let (mut ranked, mut from) = (Vec::new(), Some(FIRST));
            while let Some(at) = from
                && let Some((order, nodes)) = self.next_ready(state, schema, at)?
                && order.0 <= 1
            {
                ranked.extend(nodes);
                from = after(order);
            }
            let declared = |node| {
                let decl = schema.numbered(state.target_of(node)?.0).ok()?;
                Some(matches!(decl.order, Order::Ranked { .. }))
            };
            if ranked.iter().any(|&node| declared(node) == Some(true)) {
                return Ok(NextStage::Dag(ranked));
            }
        }
        let width = work.policy().max_workers().get().min(16);
        if !schema.has_footprints() && width > 1 && !first_blocked {
            let window = self.speculation_window(state, schema, width)?;
            if window.len() >= 2 {
                return Ok(NextStage::Speculate(window));
            }
        }
        let canonical = matches!(dispatch, Dispatch::Commit);
        let work = (work, first_blocked, canonical);
        let accepted = self.settle_first(state, schema, roots, work, report)?;
        Ok(if accepted.is_empty() {
            NextStage::Idle
        } else {
            NextStage::Settled(accepted)
        })
    }

    fn settle_first(
        &mut self,
        state: &mut DerivedState,
        schema: &Schema,
        roots: (&RowSpace, &IndexSet),
        (work, first_blocked, canonical): (&Work, bool, bool),
        report: &mut DerivedReport,
    ) -> Result<Vec<NodeId>, Error> {
        let (mut cycle, mut from, mut ordered) = (None, Some(FIRST), false);
        while let Some(at) = from
            && let Some((key @ (tier, _, _), bucket)) = self.next_ready(state, schema, at)?
        {
            let scalar = is_scalar(tier);
            if ordered && !scalar {
                from = Some((6, 0, 0));
                continue;
            }
            // A blocked ordered stage leaves only the unranked scalars.
            ordered |= matches!(tier, 1 | 2);
            from = match tier {
                1 | 2 => Some((4, 0, 0)),
                _ => after(key),
            };
            let blocked = cycle.is_some();
            let mut nodes = Vec::new();
            for node in bucket {
                let Some(target) = state.target_of(node) else {
                    continue;
                };
                let decl = schema.numbered(target.0)?;
                if scalar && (decl.indexed > 1 && blocked || !blocked && state.holds(key)) {
                    continue;
                }
                nodes.push(node);
                cycle.get_or_insert(Error::DerivedCycle {
                    entity: target.1,
                    output: decl.output(),
                });
            }
            if first_blocked && tier == 1 {
                continue;
            }
            let (witnessed, own): (Vec<_>, Vec<_>) = nodes
                .into_iter()
                .partition(|&node| state.target_of(node).is_some_and(|t| state.witnesses(t)));
            let mut uncounted = DerivedReport::default();
            for (nodes, report) in [(own, &mut *report), (witnessed, &mut uncounted)] {
                if nodes.is_empty() {
                    continue;
                }
                let (accepted, _) = state.settle_bucket(&nodes, roots, work, report, canonical)?;
                if !accepted.is_empty() {
                    return Ok(accepted);
                }
            }
        }
        cycle.map_or_else(|| Ok(Vec::new()), Err)
    }
}
