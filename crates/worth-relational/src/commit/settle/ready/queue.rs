//! One producer's unsettled nodes in dispatch order. The tree is persistent,
//! so a speculative chain forks the whole ready set in O(1) and maintains
//! its own later stages by the same edits the canonical frontier makes.
use worth_ptree::{Count, Edit, HeapNodeStore, PTree};
use worth_signal::NodeId;

use crate::derived::wave::OrderKey;

/// `None` sorts before every node of its order.
type Place = (OrderKey, Option<NodeId>);

#[derive(Clone)]
pub(super) struct Queue(PTree<Place, (), Count, HeapNodeStore>);

impl Queue {
    pub(super) fn new() -> Self {
        Self(PTree::new(HeapNodeStore::new()))
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn add(&mut self, places: Vec<(OrderKey, NodeId)>) {
        let puts = places.into_iter().map(|(o, n)| Edit::Put((o, Some(n)), ()));
        let Ok(next) = std::mem::take(&mut self.0).edit_owned(puts);
        self.0 = next;
    }

    pub(super) fn remove(&mut self, places: Vec<(OrderKey, NodeId)>) {
        let removals = places.into_iter().map(|(o, n)| Edit::Remove((o, Some(n))));
        let Ok(next) = std::mem::take(&mut self.0).edit_owned(removals);
        self.0 = next;
    }

    /// The earliest order at or after `from`.
    pub(super) fn first_from(&self, from: OrderKey) -> Option<OrderKey> {
        let mut found = None;
        let Ok(()) = self.0.visit_while((from, None).., false, |place, ()| {
            found = Some(place.0);
            false
        });
        found
    }

    pub(super) fn at(&self, order: OrderKey, nodes: &mut Vec<NodeId>) {
        let Ok(()) = self.0.visit_while((order, None).., false, |place, ()| {
            let here = place.0 == order;
            nodes.extend(place.1.filter(|_| here));
            here
        });
    }
}

/// The order right after `order`, if any.
pub(in crate::commit) fn after((tier, rank, stage): OrderKey) -> Option<OrderKey> {
    if let Some(stage) = stage.checked_add(1) {
        return Some((tier, rank, stage));
    }
    match rank.checked_add(1) {
        Some(rank) => Some((tier, rank, 0)),
        None => tier.checked_add(1).map(|tier| (tier, 0, 0)),
    }
}
