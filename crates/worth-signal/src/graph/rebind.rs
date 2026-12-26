//! Hydrating parts exported under other ids: a graph reopened cold declares
//! its nodes afresh, so after removals, reused slots or a new declaration
//! order its ids differ from the exporter's. The caller binds each exported
//! id to the node declared for it, and every id in the parts is rewritten
//! through that binding before the parts are admitted.

use std::collections::{BTreeMap, BTreeSet};
use worth_ptree::RegionLaw;

use crate::graph::bounds::{GraphKey, GraphRow, GraphStore, GraphValue};
use crate::graph::node::NodeId;
use crate::graph::settled::{SettledParts, SettledRead};
use crate::graph::Graph;
use crate::{Error, StoreFault};

impl<K: GraphKey, V: GraphValue, R: GraphRow, N: GraphStore<K, R>, G: RegionLaw>
    Graph<K, V, R, N, G>
{
    /// [`Graph::hydrate_settled`] for parts exported under other ids:
    /// `binding` maps each exported id to the node of this graph declared
    /// for it, typically by a key the caller keeps stable across reopens.
    /// Refuses, with no effect, a binding that maps two ids to one node, or
    /// that leaves a node of the parts or a node one reads unbound; then
    /// every refusal of [`Graph::hydrate_settled`] applies to the bound
    /// parts, including a node bound to one declared as another shape.
    pub fn hydrate_settled_as(
        &mut self,
        parts: SettledParts<K, V, G>,
        binding: &BTreeMap<NodeId, NodeId>,
    ) -> Result<(), StoreFault<N::Error>> {
        let parts = rebind(parts, binding)?;
        self.hydrate_settled(parts)
    }
}

/// `parts` with every id rewritten through `binding`.
fn rebind<K, V, G: RegionLaw>(
    mut parts: SettledParts<K, V, G>,
    binding: &BTreeMap<NodeId, NodeId>,
) -> Result<SettledParts<K, V, G>, Error> {
    let mut targets = BTreeSet::new();
    for node in binding.values() {
        if !targets.insert(*node) {
            return Err(Error::InvalidSettled { node: *node });
        }
    }
    for settled in &mut parts.nodes {
        let exported = settled.node;
        let bound = |node: &NodeId| {
            binding
                .get(node)
                .copied()
                .ok_or(Error::InvalidSettled { node: exported })
        };
        settled.node = bound(&exported)?;
        for read in &mut settled.reads {
            if let SettledRead::Node { node, .. } = read {
                *node = bound(node)?;
            }
        }
    }
    Ok(parts)
}
