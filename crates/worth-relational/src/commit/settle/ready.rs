//! Incremental ordered ready set maintained from `Stages::ready_entered` and
//! `DerivedState::departed`.
//!
//! A node enters once when it is marked or declared and leaves once when it
//! settles or its target goes. Choosing a stage seeks the producers' queues
//! instead of visiting the remaining population, so `N` distinct ranks cost
//! `O(N log N)` whether they settle one by one, in speculative chains
//! or, for a refined schema, through the prefix that `ranked` feeds.
mod follow;
mod history;
mod order;
mod queue;
mod ranked;
mod window;

use std::collections::BTreeMap;

use worth_exec::Work;
use worth_id::{EntityId, SchemaAspectId};
use worth_ptree::{Count, Edit, HeapNodeStore, PTree};
use worth_signal::NodeId;

pub(in crate::commit) use self::queue::after;
use self::queue::Queue;
pub(super) use self::ranked::Ranked;
use crate::derived::wave::{is_scalar, order_in_target, Dispatch, OrderKey, Visible};
use crate::derived::{DerivedReport, DerivedState};
use crate::indexes::IndexSet;
use crate::rows::RowSpace;
use crate::schema::{Order, Schema};
use crate::Error;

pub(super) const FIRST: OrderKey = (0, 0, 0);

pub(super) enum NextStage {
    Settled(Vec<NodeId>),
    Dag(Vec<NodeId>),
    /// Orders, not nodes: a chain applied before another in the same window
    /// may replace the graph and every node of it.
    Speculate(Vec<OrderKey>),
    Withheld,
    Idle,
}

#[derive(Clone)]
pub(super) struct OrderedReady {
    entries: PTree<NodeId, (u32, OrderKey), Count, HeapNodeStore>,
    queues: BTreeMap<u32, Queue>,
    /// Empty unless the schema is refined, which never speculates: a fork
    /// for a speculative chain has nothing here to copy.
    pub(super) ranked: Ranked,
    pub(super) rank_lookups: u64,
    /// Nodes and queues visited by every decision above.
    pub(super) visits: u64,
}

impl OrderedReady {
    pub(super) fn new() -> Self {
        Self {
            entries: PTree::new(HeapNodeStore::new()),
            queues: BTreeMap::new(),
            ranked: Ranked::default(),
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
        self.ranked.clear();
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
            if let Order::Ranked { stage, .. } = decl.order {
                self.rank_lookups += 1;
                if schema.refined() {
                    let root = (state.item(schema, rows, node)?, state.partition(node)?);
                    self.ranked.enter(node, root, stage);
                }
            }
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
        let puts = fresh.into_iter().map(|(n, e)| Edit::Put(n, e));
        let Ok(entries) = std::mem::take(&mut self.entries).edit_owned(puts);
        self.entries = entries;
        Ok(())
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
                removals.push(Edit::Remove(node));
                self.ranked.leave(node);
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
                // The last stage has none, so the walk strictly advances.
                let later = (first.2.checked_add(1)).filter(|_| !ranked);
                at = later.and_then(|stage| queue.first_from((first.0, first.1, stage)));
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

    /// Select and settle the next stage from the incremental ready set.
    pub(super) fn next_stage(
        &mut self,
        state: &mut DerivedState,
        schema: &Schema,
        roots: (&RowSpace, &IndexSet, &crate::schema::Parents<'_>),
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
        if schema.refined() {
            // The prefix picks the ranked nodes: here only the producers
            // before them, and whether any of them may run.
            let ranked = self.next_order(state, schema, (1, 0, 0))?;
            if ranked.is_some_and(|order| order.0 == 1) {
                let before = self.next_order(state, schema, FIRST)?;
                let before = before.filter(|order| order.0 == 0);
                let nodes = before.map(|order| self.nodes_at(state, schema, order));
                return Ok(NextStage::Dag(nodes.transpose()?.unwrap_or_default()));
            }
        } else if schema.has_footprints() {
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
        roots: (&RowSpace, &IndexSet, &crate::schema::Parents<'_>),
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
                let (accepted, _) = state.settle_bucket(
                    &nodes,
                    (roots.0, roots.1),
                    work,
                    report,
                    canonical,
                    Some(roots.2),
                )?;
                if !accepted.is_empty() {
                    return Ok(accepted);
                }
            }
        }
        cycle.map_or_else(|| Ok(Vec::new()), Err)
    }
}
