//! Disclosed rows from postings, interval and spatial probes.

use worth_authz::DisclosedField;

use worth_relational::{DisclosedFields, IndexQuery, KeyProbe};

use super::{entity::decode, DisclosedEntity, Pinned};
use crate::schema::{EntityLayout, Predicate};
use crate::Error;

use worth_query_decl::IndexProbe;

/// The rows a declared postings, interval or spatial index answers for
/// `probe`, in entity order.
pub(crate) fn probe<E>(
    pinned: &Pinned,
    index: &'static str,
    probe: &IndexProbe,
) -> Result<Vec<DisclosedEntity<E>>, Error> {
    let lowered = pinned.core.lowered.index(index)?;
    let layout = pinned.core.lowered.layout(lowered.table)?;
    let view = &*pinned.view()?;
    let fields = layout.field_aspects();
    let predicate = Predicate::new(index, lowered.plan, probe)?;
    let aspect = predicate.aspect;
    let rows = match &predicate.query {
        IndexQuery::Exact(k) => view.probe_fields(aspect, KeyProbe::Exact(k), &fields)?,
        IndexQuery::All(k) => view.probe_fields(aspect, KeyProbe::All(k), &fields)?,
        IndexQuery::Any(k) => view.probe_fields(aspect, KeyProbe::Any(k), &fields)?,
        IndexQuery::Range(a, b) => view.probe_fields(aspect, KeyProbe::Range(a, b), &fields)?,
        IndexQuery::Stab(p) => view.stab_fields(aspect, p, &fields)?,
        IndexQuery::Spatial(area) | IndexQuery::Overlap(area, _) => {
            view.spatial_fields(aspect, area, &fields)?
        }
    };
    Ok(entities(layout, rows)?
        .into_iter()
        .filter(|row| row.matches(&predicate))
        .collect())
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
