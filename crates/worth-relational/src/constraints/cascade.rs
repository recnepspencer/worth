//! Deleting an entity: the closure of what goes with it (owned children,
//! cascading sources) and the verified admission of that set against every
//! edge's delete rule.

use super::{preview_sees, Observes};
use crate::kernel::{admit_cascade, CascadeEdge, EdgeRule};
use crate::rows::{sources, targets, Draft};
use crate::{Error, Schema};
use std::collections::{BTreeMap, BTreeSet};
use worth_id::EntityId;
use worth_value::{DeleteRule, GraphBreach};

/// The entities deleting `root` deletes, root first, admitted by the
/// cascade kernel; a blocking edge whose source survives refuses.
pub(crate) fn deletion_set(
    schema: &Schema,
    draft: &mut Draft,
    root: EntityId,
    preview: Option<&Observes>,
) -> Result<Vec<EntityId>, Error> {
    let mut members = vec![root];
    let mut doomed = BTreeSet::from([root]);
    let mut nodes = Vec::new();
    let mut index = BTreeMap::new();
    let mut node = |id| {
        *index.entry(id).or_insert_with(|| {
            nodes.push(id);
            nodes.len() - 1
        })
    };
    let mut edges = Vec::new();
    let mut at = 0;
    while let Some(&id) = members.get(at) {
        let here = node(id);
        let mut visit = |other, rule| -> Result<(), Error> {
            if preview_sees(preview, other)? {
                if matches!(rule, EdgeRule::Owned | EdgeRule::Cascade) && doomed.insert(other) {
                    members.push(other);
                }
                let there = node(other);
                let (from, to) = if rule == EdgeRule::Owned {
                    (here, there)
                } else {
                    (there, here)
                };
                edges.push(CascadeEdge { from, to, rule });
            }
            Ok(())
        };
        for decl in schema.relations() {
            // Only owned outgoing edges constrain deletion of their source.
            if decl.owned() && decl.from() == id.table() {
                for child in targets(draft, id, decl.kind())? {
                    visit(child, EdgeRule::Owned)?;
                }
            }
            // Producer links may be withdrawn by the same edit. Their
            // surviving anchors are mandatory inputs to withdrawal::withdrawn
            // after claims close. Tx::unlink preserves target-only edges.
            if decl.to() == id.table() && !decl.owned() && !schema.emitted_link(decl.kind()) {
                let rule = match decl.on_delete() {
                    DeleteRule::Block => EdgeRule::Block,
                    DeleteRule::Cascade => EdgeRule::Cascade,
                    DeleteRule::Detach => EdgeRule::Detach,
                };
                for source in sources(draft, id, decl.kind())? {
                    visit(source, rule)?;
                }
            }
        }
        at += 1;
    }
    let deleted = nodes.iter().map(|id| doomed.contains(id)).collect();
    if let Some(edge) = admit_cascade(&deleted, &edges) {
        let entity = edges
            .get(edge)
            .and_then(|e| nodes.get(e.to))
            .copied()
            .unwrap_or(root);
        return Err(Error::Law {
            law: GraphBreach::BlockedDelete,
            entity,
        });
    }
    Ok(members)
}
