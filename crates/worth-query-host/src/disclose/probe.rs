//! Disclosed rows from postings, interval and spatial probes.

use worth_authz::DisclosedField;
use worth_relational::{DisclosedFields, KeyProbe};
use worth_value::Value;

use super::{entity::decode, DisclosedEntity, Pinned};
use crate::schema::{bounds, grid, overlaps, EntityLayout, IndexPlan};
use crate::Error;

/// A probe of a declared postings, interval or spatial index.
#[derive(Clone, Debug)]
pub enum IndexProbe {
    /// Rows posted under this key.
    Exact(Value),
    /// Rows posted under every key.
    All(Vec<Value>),
    /// Rows posted under any key.
    Any(Vec<Value>),
    /// Rows posted under a key in `low..=high`.
    Range(Value, Value),
    /// Rows of an interval index whose interval holds the point.
    Stab(Value),
    /// Rows of a spatial index whose box shares a point with this encoded
    /// `SpatialBox` ([`IndexProbe::overlapping`]).
    Overlaps(Value),
}

impl IndexProbe {
    /// Rows of a spatial index whose box meets `area`.
    pub fn overlapping<const D: usize>(
        area: worth_query_decl::SpatialBox<D>,
    ) -> Result<Self, Error> {
        Ok(Self::Overlaps(worth_query_decl::FieldType::to_value(area)?))
    }
}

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
    let rows = match (lowered.plan, probe) {
        (IndexPlan::Postings { aspect }, IndexProbe::Exact(key)) => {
            view.probe_fields(aspect, KeyProbe::Exact(key), &fields)?
        }
        (IndexPlan::Postings { aspect }, IndexProbe::All(keys)) => {
            view.probe_fields(aspect, KeyProbe::All(keys), &fields)?
        }
        (IndexPlan::Postings { aspect }, IndexProbe::Any(keys)) => {
            view.probe_fields(aspect, KeyProbe::Any(keys), &fields)?
        }
        (IndexPlan::Postings { aspect }, IndexProbe::Range(low, high)) => {
            view.probe_fields(aspect, KeyProbe::Range(low, high), &fields)?
        }
        (IndexPlan::Interval { aspect }, IndexProbe::Stab(point)) => {
            view.stab_fields(aspect, point, &fields)?
        }
        (
            IndexPlan::Spatial {
                aspect,
                field,
                axes,
            },
            IndexProbe::Overlaps(area),
        ) => return overlapping(view, layout, (aspect, field, axes), area, &fields),
        _ => {
            return Err(Error::unsupported(
                index,
                "the probe does not fit the declared index kind",
            ))
        }
    };
    entities(layout, rows)
}

/// The grid candidates of a spatial index narrowed by the exact test on the
/// box each reader observes; a withheld box never matches.
fn overlapping<E>(
    view: &worth_relational::ReadView,
    layout: &EntityLayout,
    (aspect, field, axes): (worth_id::SchemaAspectId, usize, u8),
    area: &Value,
    fields: &[worth_id::SchemaAspectId],
) -> Result<Vec<DisclosedEntity<E>>, Error> {
    let refused = Error::unsupported("probe", "the area is not a box of the index's axes");
    let area = bounds(area, axes).ok_or(refused)?;
    let Some(cells) = grid(area) else {
        return Ok(Vec::new());
    };
    let rows = entities(layout, view.spatial_fields(aspect, &cells, fields)?)?;
    Ok(rows
        .into_iter()
        .filter(|row| match row.slots().get(field) {
            Some(Some(DisclosedField::Value(value))) => {
                bounds(value, axes).is_some_and(|found| overlaps(&found, &area))
            }
            _ => false,
        })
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
