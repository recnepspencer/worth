//! Incremental ordered ready set maintained from `Stages::entered`.
//!
//! Instead of rebuilding `buckets` over all unsettled nodes after every
//! publication (`O(N²/2)`), each node enters once when marked/declared and
//! leaves once when settled (`O(N log N)` across distinct ranks).
use std::collections::{BTreeMap, BTreeSet};

use worth_exec::Work;
use worth_id::{EntityId, SchemaAspectId};
use worth_signal::NodeId;

use crate::derived::wave::{is_scalar, order_in_target, Dispatch, OrderKey, Visible};
use crate::derived::{DerivedReport, DerivedState};
use crate::indexes::IndexSet;
use crate::rows::RowSpace;
use crate::schema::{Order, Schema};
use crate::Error;

#[derive(Clone, Copy)]
struct Entry {
    order: OrderKey,
    entity: EntityId,
    decl: u32,
    output: SchemaAspectId,
    is_ranked: bool,
    is_emitter: bool,
    indexed: u8,
}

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

#[derive(Default)]
pub(super) struct OrderedReady {
    entries: BTreeMap<NodeId, Entry>,
    by_order: BTreeMap<OrderKey, BTreeSet<NodeId>>,
    unsettled_outputs: BTreeMap<SchemaAspectId, usize>,
    pub(super) rank_lookups: u64,
}

impl OrderedReady {
    pub(super) fn seed(
        &mut self,
        state: &DerivedState,
        schema: &Schema,
        rows: &RowSpace,
        sees: Option<&Visible<'_>>,
    ) -> Result<(), Error> {
        self.clear();
        self.ingest(state, schema, rows, sees, state.unsettled())
    }

    pub(super) fn clear(&mut self) {
        self.entries.clear();
        self.by_order.clear();
        self.unsettled_outputs.clear();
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
        for node in nodes {
            if self.entries.contains_key(&node) {
                continue;
            }
            if state.graph.is_current(node).unwrap_or(true) {
                continue;
            }
            let Some(target) = state.target_of(node) else {
                continue;
            };
            let (number, id) = (target.0, target.1);
            let decl = schema.numbered(number)?;
            if let Some(sees) = preview
                && (!matches!(decl.order, Order::Unranked) || decl.fixed.is_some())
                && !sees(state.preview_root(schema, rows, node, id)?)?
            {
                continue;
            }
            let is_ranked = matches!(decl.order, Order::Ranked { .. });
            if is_ranked {
                self.rank_lookups += 1;
            }
            let order = order_in_target(schema, rows, decl, target)?;
            let output = decl.output();
            let entry = Entry {
                order,
                entity: id,
                decl: number,
                output,
                is_ranked,
                is_emitter: !decl.emits.is_empty(),
                indexed: decl.indexed,
            };
            self.entries.insert(node, entry);
            self.by_order.entry(order).or_default().insert(node);
            *self.unsettled_outputs.entry(output).or_default() += 1;
        }
        Ok(())
    }

    pub(super) fn prune(&mut self, state: &DerivedState, nodes: &[NodeId]) {
        for &node in nodes {
            if state.graph.is_current(node).unwrap_or(true) {
                self.remove(node);
            }
        }
    }

    /// Prune any entries whose graph node became current or disappeared.
    pub(super) fn sync_settled(&mut self, state: &DerivedState) {
        let done: Vec<NodeId> = self
            .entries
            .keys()
            .copied()
            .filter(|&node| state.graph.is_current(node).unwrap_or(true))
            .collect();
        for node in done {
            self.remove(node);
        }
    }

    fn remove(&mut self, node: NodeId) {
        let Some(entry) = self.entries.remove(&node) else {
            return;
        };
        if let Some(bucket) = self.by_order.get_mut(&entry.order) {
            bucket.remove(&node);
            if bucket.is_empty() {
                self.by_order.remove(&entry.order);
            }
        }
        if let Some(count) = self.unsettled_outputs.get_mut(&entry.output) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                self.unsettled_outputs.remove(&entry.output);
            }
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Build name-boundary holds directly from the incremental ready set.
    pub(super) fn hold_after(
        &self,
        state: &mut DerivedState,
        schema: &Schema,
        unnamed: impl IntoIterator<Item = (SchemaAspectId, EntityId, u64)>,
    ) -> Result<bool, Error> {
        if !schema.names_emissions() {
            state.release_hold();
            return Ok(false);
        }
        let staged = schema.refined();
        let keys = self
            .entries
            .values()
            .map(|e| (e.order, e.is_emitter && !(staged && e.is_ranked)));
        state.hold_from_keys(schema, keys, unnamed)
    }

    fn awaits_ready(&self, schema: &Schema, decl: u32) -> Result<bool, Error> {
        let awaits = schema.numbered(decl)?.awaits();
        Ok(awaits
            .iter()
            .all(|a| !self.unsettled_outputs.contains_key(a)))
    }

    /// Select and settle the next stage from the incremental ready set.
    pub(super) fn next_stage(
        &self,
        state: &mut DerivedState,
        schema: &Schema,
        roots: (&RowSpace, &IndexSet),
        work: &Work,
        report: &mut DerivedReport,
        (first_blocked, dispatch): (bool, Dispatch<'_>),
    ) -> Result<NextStage, Error> {
        if self.entries.is_empty() {
            return Ok(
                if state.has_unsettled() && matches!(dispatch, Dispatch::Preview(Some(_))) {
                    NextStage::Withheld
                } else {
                    NextStage::Idle
                },
            );
        }
        if schema.has_footprints() {
            let mut ranked = Vec::new();
            let mut declared = false;
            for (&key, nodes) in &self.by_order {
                if key.0 > 1 {
                    break;
                }
                if state.holds_blocked(key) {
                    continue;
                }
                for &node in nodes {
                    let Some(entry) = self.entries.get(&node) else {
                        continue;
                    };
                    if !self.awaits_ready(schema, entry.decl)? {
                        continue;
                    }
                    declared |= entry.is_ranked;
                    ranked.push(node);
                }
            }
            if declared {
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
        let accepted = self.settle_first(
            state,
            schema,
            roots,
            work,
            report,
            first_blocked,
            matches!(dispatch, Dispatch::Commit),
        )?;
        Ok(if accepted.is_empty() {
            NextStage::Idle
        } else {
            NextStage::Settled(accepted)
        })
    }

    fn ready_in(&self, schema: &Schema, bucket: &BTreeSet<NodeId>) -> Result<Vec<NodeId>, Error> {
        let mut ready = Vec::new();
        for &node in bucket {
            if let Some(entry) = self.entries.get(&node)
                && self.awaits_ready(schema, entry.decl)?
            {
                ready.push(node);
            }
        }
        Ok(ready)
    }

    fn speculation_window(
        &self,
        state: &DerivedState,
        schema: &Schema,
        width: usize,
    ) -> Result<Vec<RankSlot>, Error> {
        let mut window: Vec<RankSlot> = Vec::new();
        let mut seen_clusters = BTreeSet::new();
        for (&order, nodes) in &self.by_order {
            if state.holds_blocked(order) {
                continue;
            }
            let ready = self.ready_in(schema, nodes)?;
            if ready.is_empty() {
                continue;
            }
            if order.0 == 0 {
                return Ok(Vec::new());
            }
            if order.0 > 1 {
                break;
            }
            if window.last().is_some_and(|slot| slot.order.1 == order.1) {
                continue;
            }
            let clusters: Vec<u64> = ready
                .iter()
                .filter_map(|&n| state.output_of(n).map(|k| k.cluster()))
                .collect();
            let crossed = ready.iter().any(|&n| {
                state
                    .target_of(n)
                    .is_some_and(|t| state.crossed_targets.contains(&t))
            });
            if crossed && clusters.iter().any(|c| seen_clusters.contains(c)) {
                continue;
            }
            seen_clusters.extend(clusters);
            window.push(RankSlot {
                order,
                nodes: ready,
            });
            if window.len() == width {
                break;
            }
        }
        Ok(window)
    }

    fn settle_first(
        &self,
        state: &mut DerivedState,
        schema: &Schema,
        roots: (&RowSpace, &IndexSet),
        work: &Work,
        report: &mut DerivedReport,
        first_blocked: bool,
        canonical: bool,
    ) -> Result<Vec<NodeId>, Error> {
        let mut cycle = None;
        let mut ordered = false;
        for (&key @ (tier, _, _), bucket) in &self.by_order {
            if state.holds_blocked(key) {
                continue;
            }
            let scalar = is_scalar(tier);
            if ordered && !scalar {
                continue;
            }
            let blocked = cycle.is_some();
            let mut nodes = Vec::new();
            let mut any_ready = false;
            for &node in bucket {
                let Some(entry) = self.entries.get(&node) else {
                    continue;
                };
                if !self.awaits_ready(schema, entry.decl)? {
                    continue;
                }
                any_ready = true;
                if scalar && (entry.indexed > 1 && blocked || !blocked && state.holds(key)) {
                    continue;
                }
                nodes.push(node);
                cycle.get_or_insert(Error::DerivedCycle {
                    entity: entry.entity,
                    output: entry.output,
                });
            }
            if !any_ready {
                continue;
            }
            ordered |= matches!(tier, 1 | 2);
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
    pub(super) fn next_for_rank(
        &self,
        state: &DerivedState,
        schema: &Schema,
        rank: u64,
    ) -> Result<Option<(OrderKey, Vec<NodeId>)>, Error> {
        for (&order, bucket) in &self.by_order {
            if order.0 > 1 || (order.0 == 1 && order.1 > rank) {
                break;
            }
            if !state.holds_blocked(order) {
                let ready = self.ready_in(schema, bucket)?;
                if !ready.is_empty() {
                    return Ok(Some((order, ready)));
                }
            }
        }
        Ok(None)
    }
}
