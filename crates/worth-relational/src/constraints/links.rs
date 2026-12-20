//! A stored pointer and its outgoing half-edge are admitted together.
//! Check either side's changes against the final candidate, including clears.
use crate::rows::{aspect_key, locate, targets, Draft, Edge, RowChange, Scope};
use crate::{Error, Schema};
use std::collections::BTreeSet;
use worth_id::EntityId;
use worth_value::Value;

/// WAL replay has no transaction to check the directory and edge halves.
pub(crate) fn check_replayed_links(
    schema: &Schema,
    rows: &crate::rows::RowSpace,
    changes: &[RowChange],
) -> Result<(), Error> {
    if !schema.has_links() {
        return Ok(());
    }
    let mut draft = Draft::new(rows.clone());
    super::check_referential_integrity(&mut draft, changes, None)?;
    for change in changes {
        if let Some(edge) = Edge::from_row(&change.key)
            && let Ok(relation) = schema.relation(edge.kind)
            && relation.linked_field().is_some()
            && (edge.from.table() != relation.from() || edge.to.table() != relation.to())
        {
            return Err(Error::DanglingReference {
                entity: edge.from,
                what: "incorrect linked endpoints",
            });
        }
    }
    check_links(schema, &mut draft, changes)
}

pub(super) fn check_links(
    schema: &Schema,
    draft: &mut Draft,
    changes: &[RowChange],
) -> Result<(), Error> {
    if !schema.has_links() {
        return Ok(());
    }
    let mut checked = BTreeSet::new();
    for change in changes {
        let key = &change.key;
        if key.scope() == Scope::Branch {
            let id = Edge::from_row(key).map_or(key.entity(), |e| e.from);
            if !schema.links(id.table()).is_empty() && checked.insert(id) {
                check_source(schema, draft, id)?;
            }
        }
    }
    Ok(())
}

pub(super) fn check_source(schema: &Schema, draft: &mut Draft, id: EntityId) -> Result<(), Error> {
    for &(kind, aspect, optional) in schema.links(id.table()) {
        let edges = targets(draft, id, kind)?;
        let valid = if let Some(at) = locate(draft, id)? {
            let field = draft.get(&aspect_key(at, id, aspect))?;
            match field.as_ref().map(|cell| cell.inline()) {
                Some(Some([Value::Entity(to)])) => {
                    edges == [*to]
                        && to.table() == schema.relation(kind)?.to()
                        && locate(draft, *to)?.is_some()
                }
                None | Some(Some([])) => optional && edges.is_empty(),
                Some(Some(_) | None) => false,
            }
        } else {
            edges.is_empty()
        };
        if !valid {
            return Err(Error::DanglingReference {
                entity: id,
                what: "linked field and relation disagree",
            });
        }
    }
    Ok(())
}
