//! Deleting an entity: the closure of what goes with it (owned children,
//! cascading sources) and the verified admission of that set against every
//! edge's delete rule.

use std::collections::BTreeMap;

use worth_id::EntityId;

use super::graph::{sources, targets};
use crate::kernel::{admit_cascade, CascadeEdge, EdgeRule};
use crate::rows::Draft;
use crate::schema::{DeleteRule, Schema};
use crate::{Error, GraphLaw};

/// The entities deleting `root` deletes, root first, admitted by the
/// cascade kernel; a blocking edge whose source survives refuses.
pub(crate) fn deletion_set(
    schema: &Schema,
    draft: &mut Draft,
    root: EntityId,
) -> Result<Vec<EntityId>, Error> {
    let mut members = vec![root];
    let mut index = BTreeMap::from([(root, 0usize)]);
    let mut at = 0;
    while at < members.len() {
        let entity = members[at];
        for decl in schema.relations() {
            let mut joining = Vec::new();
            if decl.owned && decl.from == entity.table() {
                joining.extend(targets(draft, entity, decl.kind)?);
            }
            if decl.on_delete == DeleteRule::Cascade && !decl.owned && decl.to == entity.table() {
                joining.extend(sources(draft, entity, decl.kind)?);
            }
            for next in joining {
                if let std::collections::btree_map::Entry::Vacant(e) = index.entry(next) {
                    e.insert(members.len());
                    members.push(next);
                }
            }
        }
        at += 1;
    }
    let deleted_count = members.len();
    let mut edges = Vec::new();
    let mut nodes = members.clone();
    let mut node = |entity: EntityId, nodes: &mut Vec<EntityId>| -> usize {
        *index.entry(entity).or_insert_with(|| {
            nodes.push(entity);
            nodes.len() - 1
        })
    };
    for member in members {
        for decl in schema.relations() {
            if decl.from == member.table() {
                let rule = if decl.owned {
                    EdgeRule::Owned
                } else {
                    EdgeRule::Detach
                };
                for target in targets(draft, member, decl.kind)? {
                    let (from, to) = (node(member, &mut nodes), node(target, &mut nodes));
                    edges.push(CascadeEdge { from, to, rule });
                }
            }
            if decl.to == member.table() {
                let rule = match decl.on_delete {
                    _ if decl.owned => EdgeRule::Detach,
                    DeleteRule::Block => EdgeRule::Block,
                    DeleteRule::Cascade => EdgeRule::Cascade,
                    DeleteRule::Detach => EdgeRule::Detach,
                };
                for source in sources(draft, member, decl.kind)? {
                    let (from, to) = (node(source, &mut nodes), node(member, &mut nodes));
                    edges.push(CascadeEdge { from, to, rule });
                }
            }
        }
    }
    let deleted: Vec<bool> = (0..nodes.len()).map(|at| at < deleted_count).collect();
    match admit_cascade(&deleted, &edges) {
        None => Ok(nodes[..deleted_count].to_vec()),
        Some(edge) => Err(Error::Law {
            law: GraphLaw::BlockedDelete,
            entity: nodes[edges[edge].to],
        }),
    }
}
