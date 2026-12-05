//! The lease nodes one reservation charges: a prefix of one lease's lineage,
//! tip first. A lineage is immutable once its node exists, so a reservation
//! names the prefix by sharing that node instead of copying each identity.

use std::sync::Arc;

use super::LeaseNode;

#[derive(Debug, Default)]
pub(in crate::authority) struct ChargedLineage {
    tip: Option<Arc<LeaseNode>>,
    len: usize,
}

impl ChargedLineage {
    /// Charges no node.
    pub(in crate::authority) fn empty() -> Self {
        Self::default()
    }

    /// The first `len` nodes from `tip` toward the root.
    pub(in crate::authority) fn prefix(tip: &Arc<LeaseNode>, len: usize) -> Self {
        if len == 0 {
            return Self::empty();
        }
        Self {
            tip: Some(Arc::clone(tip)),
            len,
        }
    }

    /// Every node from `tip` to the root.
    pub(in crate::authority) fn whole(tip: &Arc<LeaseNode>) -> Self {
        let len = std::iter::successors(Some(tip.as_ref()), |node| node.parent.as_deref()).count();
        Self::prefix(tip, len)
    }

    pub(in crate::authority) fn nodes(&self) -> impl Iterator<Item = &LeaseNode> + '_ {
        std::iter::successors(self.tip.as_deref(), |node| node.parent.as_deref()).take(self.len)
    }

    pub(in crate::authority) fn ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.nodes().map(|node| node.id)
    }

    pub(in crate::authority) fn contains(&self, id: u64) -> bool {
        self.ids().any(|charged| charged == id)
    }

    pub(in crate::authority) fn is_empty(&self) -> bool {
        self.len == 0
    }
}
