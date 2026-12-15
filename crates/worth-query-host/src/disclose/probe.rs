//! Disclosed rows from ordered, postings, interval and spatial probes.

use worth_authz::DisclosedField;

use worth_relational::{DisclosedFields, IndexQuery, KeyProbe};

use super::{entity::decode, DisclosedEntity, Pinned};
use crate::schema::{EntityLayout, Predicate};
use crate::Error;

use worth_query_decl::IndexProbe;

/// The rows a declared index answers for
/// `probe`, in entity order.
pub(crate) fn probe<E>(
    pinned: &Pinned,
    index: &'static str,
    probe: &IndexProbe,
) -> Result<Vec<DisclosedEntity<E>>, Error> {
    let lowered = pinned.core.lowered.index(index)?;
    let layout = pinned.core.lowered.layout(lowered.table)?;
    let fields = layout.field_aspects();
    let predicate = Predicate::new(index, lowered.plan, probe)?;
    let aspect = predicate.aspect;
    // A previewed commit's blobs are in its overlay, not yet the home's.
    let blobs = Some(pinned.blobs());
    pinned.read(|view| {
        let keyed = |key| view.probe_fields(aspect, key, &fields, blobs);
        let rows = match &predicate.query {
            IndexQuery::Exact(k) => keyed(KeyProbe::Exact(k))?,
            IndexQuery::All(k) => keyed(KeyProbe::All(k))?,
            IndexQuery::Any(k) => keyed(KeyProbe::Any(k))?,
            IndexQuery::Range(a, b) => keyed(KeyProbe::Range(a, b))?,
            IndexQuery::Neighbor { .. } => {
                view.neighbor_fields(aspect, &predicate.query, &fields)?
            }
            IndexQuery::Stab(p) => view.stab_fields(aspect, p, &fields)?,
            IndexQuery::Spatial(area) | IndexQuery::Overlap(area, _) => {
                view.spatial_fields(aspect, area, &fields)?
            }
        };
        Ok(entities(layout, rows)?
            .into_iter()
            .filter(|row| row.matches(&predicate))
            .collect())
    })
}

fn entities<E>(
    layout: &EntityLayout,
    rows: Vec<DisclosedFields>,
) -> Result<Vec<DisclosedEntity<E>>, Error> {
    let every: Vec<_> = (0..layout.slots.len()).collect();
    Ok(decode((layout, &every), rows)?
        .into_iter()
        .map(|(row, slots)| DisclosedEntity::new(row.entity(), slots))
        .collect())
}

impl<E> DisclosedEntity<E> {
    pub(crate) fn matches(&self, predicate: &Predicate) -> bool {
        predicate.matches(|field| match self.slots().get(field) {
            Some(Some(DisclosedField::Value(value))) => Some(value),
            _ => None,
        })
    }
}
