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
    prior: &crate::rows::RowSpace,
    rows: &crate::rows::RowSpace,
    changes: &[RowChange],
    requests: impl FnMut(u32, EntityId) -> Result<Option<crate::schema::Emissions>, Error>,
) -> Result<(), Error> {
    if !schema.has_links() && !schema.derived().iter().any(|d| !d.links.is_empty()) {
        return Ok(());
    }
    let mut draft = Draft::new(rows.clone());
    let mut opening = Draft::new(prior.clone());
    if let Some(failure) = super::withdrawn(
        schema,
        &mut opening,
        &mut draft,
        (super::affected_holders(schema, changes), &BTreeSet::new()),
        None,
        requests,
    )?
    .into_iter()
    .next()
    {
        return Err(Error::BrokenReference(failure.broken));
    }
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
    let sources = changes.iter().filter_map(|change| {
        let key = &change.key;
        if key.scope() != Scope::Branch {
            return None;
        }
        let id = Edge::from_row(key).map_or(key.entity(), |e| e.from);
        (!schema.links(id.table()).is_empty() && checked.insert(id)).then_some(id)
    });
    check_sources(schema, draft, sources)
}

/// The candidate stays fixed throughout this pass. Consecutive links to
/// one entity share its placement and claim, never their edge evidence.
pub(super) fn check_sources(
    schema: &Schema,
    draft: &mut Draft,
    sources: impl IntoIterator<Item = EntityId>,
) -> Result<(), Error> {
    let mut last = None;
    for id in sources {
        for &(kind, aspect, optional) in schema.links(id.table()) {
            let edges = targets(draft, id, kind)?;
            let valid = if let Some(at) = locate(draft, id)? {
                let field = draft.get(&aspect_key(at, id, aspect))?;
                match field.as_ref().map(|cell| cell.inline()) {
                    Some(Some([Value::Entity(to)])) => {
                        let reverse = crate::rows::in_key(id, kind, *to);
                        let same = last == Some(*to);
                        let admitted = crate::kernel::role_admitted(
                            to.table() == schema.relation(kind)?.to(),
                            edges == [*to],
                            draft.contains(&reverse)?,
                            same || locate(draft, *to)?.is_some(),
                            same || valid_claim(schema, draft, *to)?,
                        );
                        last = Some(*to);
                        admitted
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
                    what: "invalid stored reference role",
                });
            }
        }
    }
    Ok(())
}

fn valid_claim(schema: &Schema, draft: &mut Draft, id: EntityId) -> Result<bool, Error> {
    if schema.address(id.table()).is_none() {
        return Ok(true);
    }
    let Some(holder) = super::occupant(schema, draft, id)? else {
        return Ok(false);
    };
    let Some(key) = holder.key else {
        return Ok(false);
    };
    Ok(
        super::address_holder(schema, draft, holder.at, holder.owner, id.table(), &key)?
            == Some(id),
    )
}
