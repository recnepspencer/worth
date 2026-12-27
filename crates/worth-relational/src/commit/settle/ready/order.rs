//! Seeks the next order the producers' queues may dispatch.
use std::collections::BTreeSet;

use worth_signal::NodeId;

use super::{after, OrderedReady, Queue, FIRST};
use crate::derived::wave::OrderKey;
use crate::derived::DerivedState;
use crate::schema::Schema;
use crate::Error;

impl OrderedReady {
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
    pub(in crate::commit::settle) fn next_ready(
        &mut self,
        state: &DerivedState,
        schema: &Schema,
        from: OrderKey,
    ) -> Result<Option<(OrderKey, Vec<NodeId>)>, Error> {
        let Some(order) = self.next_order(state, schema, from)? else {
            return Ok(None);
        };
        Ok(Some((order, self.nodes_at(state, schema, order)?)))
    }

    /// Siblings that inherit one rank come in the order of their identities,
    /// so a cycle among them always names the same one.
    pub(super) fn nodes_at(
        &mut self,
        state: &DerivedState,
        schema: &Schema,
        order: OrderKey,
    ) -> Result<Vec<NodeId>, Error> {
        let mut nodes = Vec::new();
        for queue in self.dispatchable(schema)? {
            queue.at(order, &mut nodes);
        }
        nodes.sort_unstable();
        if order.0 == 1 && schema.has_rank_parents() {
            let mut placed = Vec::new();
            for node in nodes {
                if let Some(target) = state.target_of(node) {
                    let output = schema.numbered(target.0)?.output();
                    placed.push(((target.1, output, target), node));
                }
            }
            placed.sort_unstable();
            nodes = placed.into_iter().map(|(_, node)| node).collect();
        }
        self.visits += worth_id::usize_to_u64(self.queues.len().saturating_add(nodes.len()));
        Ok(nodes)
    }

    /// [`next_ready`](Self::next_ready), without visiting the nodes there.
    pub(super) fn next_order(
        &mut self,
        state: &DerivedState,
        schema: &Schema,
        mut from: OrderKey,
    ) -> Result<Option<OrderKey>, Error> {
        let ready = self.dispatchable(schema)?;
        let mut visits = worth_id::usize_to_u64(self.queues.len());
        let found = loop {
            visits += worth_id::usize_to_u64(ready.len());
            let Some(order) = ready.iter().filter_map(|q| q.first_from(from)).min() else {
                break None;
            };
            if !state.holds_blocked(order) {
                break Some(order);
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
    pub(in crate::commit::settle) fn next_for_rank(
        &mut self,
        state: &DerivedState,
        schema: &Schema,
        rank: u64,
    ) -> Result<Option<(OrderKey, Vec<NodeId>)>, Error> {
        let next = self.next_ready(state, schema, FIRST)?;
        Ok(next.filter(|(order, _)| *order <= (1, rank, u16::MAX)))
    }
}
