//! What a node being hydrated may read: the other parts, and whichever
//! nodes outside them the hydration admits.

use std::collections::BTreeMap;

use worth_id::Stamp;
use worth_ptree::RegionLaw;

use crate::graph::{
    bounds::{GraphKey, GraphRow, GraphStore, GraphValue},
    hot::{Ambiguous, ChangeStamps},
    node::NodeId,
    settled::SettledNode,
    slot::Slot,
    Graph,
};

/// A node as one being hydrated may read it.
pub(super) struct Stands<'a, V> {
    pub(super) value: Option<&'a V>,
    stamps: ChangeStamps,
    ambiguous: Ambiguous,
}

impl<V> Stands<'_, V> {
    /// Whether a reader that saw the output change at `seen` saw this
    /// output: the stamp is the one it changed at, and names no other.
    pub(super) fn shown_at(&self, seen: Stamp, tolerant: bool) -> bool {
        match tolerant {
            true => self.stamps.tolerant == seen && !self.ambiguous.tolerant,
            false => self.stamps.exact == seen && !self.ambiguous.exact,
        }
    }
}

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
    ) -> Option<Stands<'a, V>> {
        let at = node.index();
        if let Some(settled) = standing.named.get(&at) {
            let stamps = ChangeStamps {
                exact: settled.changed,
                tolerant: settled.changed_beyond_tolerance,
            };
            return (settled.node == node).then_some(Stands {
                value: settled.value.as_ref(),
                stamps,
                ambiguous: Ambiguous::default(),
            });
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
        stands.then(|| Stands {
            value: slot.value.as_ref(),
            stamps: self.stamps(at),
            ambiguous: self.ambiguous(at),
        })
    }

    /// Whether `settled` only adds reads to a node that settled here with
    /// none: the same output and tolerance anchor, at the change stamps
    /// they still have.
    pub(super) fn restates(&self, settled: &SettledNode<K, V, G>, upstream: Upstream) -> bool {
        let at = settled.node.index();
        let stamps = self.stamps(at);
        let same = |slot: &Slot<K, V, G>| {
            slot.deps.targets.is_empty()
                && slot.value == settled.value
                && slot.anchor() == settled.anchor.as_ref()
        };
        upstream == Upstream::Settled
            && self.exports_alone(at)
            && self.branch.slots.get(at).is_some_and(same)
            && stamps.exact == settled.changed
            && stamps.tolerant == settled.changed_beyond_tolerance
    }
}
