//! Disclosed rows from ordered, postings, interval and spatial probes.

use worth_authz::DisclosedField;

use worth_relational::{DisclosedFields, IndexQuery, KeyProbe};

use super::{entity::decode, DisclosedEntity};
use crate::home::Pinned;
use crate::Error;
use worth_query_settle::Predicate;

use worth_query_decl::lowering::RawIndexProbe;

/// The rows a declared index answers for
/// `probe`, in entity order.
pub(crate) fn probe<E>(
    pinned: &Pinned,
    index: &'static str,
    probe: &RawIndexProbe,
    selection: Option<&[usize]>,
) -> Result<Vec<DisclosedEntity<E>>, Error> {
    let lowered = pinned.core.lowered.index(index)?;
    let layout = pinned.core.lowered.layout(lowered.table())?;
    let every: Vec<_>;
    let fields = match selection {
        Some(indices) => indices,
        None => {
            every = (0..layout.field_slots().len()).collect();
            &every
        }
    };
    let predicate = lowered.predicate(index, probe)?;
    let aspects = super::entity::aspects((layout, fields))?;
    pinned.read(|view| {
        let rows = candidates(view, &predicate, &aspects)?;
        Ok(decode((layout, fields), rows)?
            .into_iter()
            .map(|(row, slots)| DisclosedEntity::new(row.entity(), slots))
            .filter(|row| row.matches(&predicate))
            .collect())
    })
}

impl<E> DisclosedEntity<E> {
    pub(crate) fn matches(&self, predicate: &Predicate) -> bool {
        predicate.window().is_none_or(|window| {
            window.admits(|field| match self.slots().get(field) {
                Some(Some(DisclosedField::Value(value))) => Some(value),
                _ => None,
            })
        })
    }
}

pub(crate) fn candidates(
    view: &worth_relational::ReadView,
    predicate: &Predicate,
    fields: &[worth_id::SchemaAspectId],
) -> Result<Vec<DisclosedFields>, Error> {
    let aspect = predicate.aspect();
    Ok(match predicate.query() {
        IndexQuery::Exact(k) => view.probe_fields(aspect, KeyProbe::Exact(k), fields)?,
        IndexQuery::All(k) => view.probe_fields(aspect, KeyProbe::All(k), fields)?,
        IndexQuery::Any(k) => view.probe_fields(aspect, KeyProbe::Any(k), fields)?,
        IndexQuery::Range(a, b) => view.probe_fields(aspect, KeyProbe::Range(a, b), fields)?,
        IndexQuery::Neighbor { .. } => view.neighbor_fields(aspect, predicate.query(), fields)?,
        IndexQuery::Stab(p) => view.stab_fields(aspect, p, fields)?,
        IndexQuery::Spatial(_) | IndexQuery::Overlap(..) => {
            view.spatial_fields(aspect, predicate.query(), fields)?
        }
    })
}
