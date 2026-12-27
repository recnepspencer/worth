//! What a node being hydrated may read: the other parts, and whichever
//! nodes outside them the hydration admits.

use std::collections::BTreeMap;

use worth_id::Stamp;
use worth_ptree::RegionLaw;

use crate::graph::{
    bounds::{GraphKey, GraphRow, GraphStore, GraphValue},
    hot::ChangeStamps,
    node::NodeId,
    settled::SettledNode,
    slot::Slot,
    Graph,
};

/// Which nodes outside the parts a hydrated node may read.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Upstream {
    /// None: every node read names a node of the parts.
    Parts,
    /// Nodes an earlier hydration admitted at the parts' revision, while
    /// the branch is still at it.
    Hydrated,
    /// Nodes settled in this graph as it stands, the parts being more of
    /// its own history at its own revision.
    Settled,
}

/// What a node read during admission may see: the parts by node, and what
/// else `upstream` admits.
pub(super) struct Standing<'a, K, V, G: RegionLaw> {
    pub(super) named: BTreeMap<usize, &'a SettledNode<K, V, G>>,
    pub(super) upstream: Upstream,
    pub(super) revision: Stamp,
}

impl<K: GraphKey, V: GraphValue, R: GraphRow, N: GraphStore<K, R>, G: RegionLaw>
    Graph<K, V, R, N, G>
{
    /// How `node`, read by a node being hydrated, stands: as the parts
    /// settle it, or, where `standing` admits it, as this graph holds it;
    /// `None` if neither.
    pub(super) fn standing_of<'a>(
        &'a self,
        node: NodeId,
        standing: &Standing<'a, K, V, G>,
    ) -> Option<(Option<&'a V>, ChangeStamps)> {
        let at = node.index();
        if let Some(settled) = standing.named.get(&at) {
            let stamps = ChangeStamps {
                exact: settled.changed,
                tolerant: settled.changed_beyond_tolerance,
            };
            return (settled.node == node).then_some((settled.value.as_ref(), stamps));
        }
        if standing.revision != self.branch.revision || self.check(node).is_err() {
            return None;
        }
        let stands = match standing.upstream {
            Upstream::Parts => false,
            Upstream::Hydrated => {
                self.branch.hydrated.stands(standing.revision, at) && !self.branch.marks[at]
            }
            // An unmarked node reads no marked one, so its own state
            // answers for everything upstream of it.
            Upstream::Settled => self.exports_alone(at),
        };
        let slot = self.branch.slots.get(at)?;
        stands.then(|| (slot.value.as_ref(), self.stamps(at)))
    }

    /// Whether `settled` only adds reads to a node that settled here with
    /// none: the same output, at the change stamps it still has.
    pub(super) fn restates(&self, settled: &SettledNode<K, V, G>, upstream: Upstream) -> bool {
        let at = settled.node.index();
        let stamps = self.stamps(at);
        let unread = |slot: &Slot<K, V, G>| slot.deps.targets.is_empty();
        upstream == Upstream::Settled
            && self.exports_alone(at)
            && self.branch.slots.get(at).is_some_and(unread)
            && stamps.exact == settled.changed
            && stamps.tolerant == settled.changed_beyond_tolerance
    }
}
