//! Disclosed rows from postings, interval and spatial probes.

use worth_authz::DisclosedField;
use worth_id::SchemaAspectId;
use worth_relational::{DisclosedFields, IndexQuery, KeyProbe};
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
    let predicate = Predicate::new(index, lowered.plan, probe)?;
    let aspect = predicate.aspect;
    let rows = match &predicate.query {
        IndexQuery::Exact(k) => view.probe_fields(aspect, KeyProbe::Exact(k), &fields)?,
        IndexQuery::All(k) => view.probe_fields(aspect, KeyProbe::All(k), &fields)?,
        IndexQuery::Any(k) => view.probe_fields(aspect, KeyProbe::Any(k), &fields)?,
        IndexQuery::Range(a, b) => view.probe_fields(aspect, KeyProbe::Range(a, b), &fields)?,
        IndexQuery::Stab(p) => view.stab_fields(aspect, p, &fields)?,
        IndexQuery::Spatial(area) => view.spatial_fields(aspect, area, &fields)?,
    };
    Ok(entities(layout, rows)?
        .into_iter()
        .filter(|row| predicate.matches(row))
        .collect())
}

/// One physical lookup, followed for a spatial index by exact refinement.
pub(crate) struct Predicate {
    pub(crate) aspect: SchemaAspectId,
    pub(crate) query: IndexQuery,
    exact: Option<(usize, u8, ([f64; 3], [f64; 3]))>,
}

impl Predicate {
    pub(crate) fn new(
        index: &'static str,
        plan: IndexPlan,
        probe: &IndexProbe,
    ) -> Result<Self, Error> {
        let unsupported = || {
            Error::unsupported(
                index,
                "the probe does not fit the declared index kind or key",
            )
        };
        let key = |value: &Value| Value::ordered_key(value).is_some();
        let mut exact = None;
        let (aspect, query) = match (plan, probe) {
            (IndexPlan::Postings { aspect }, IndexProbe::Exact(k)) if key(k) => {
                (aspect, IndexQuery::Exact(k.clone()))
            }
            (IndexPlan::Postings { aspect }, IndexProbe::All(k)) if k.iter().all(key) => {
                (aspect, IndexQuery::All(k.clone()))
            }
            (IndexPlan::Postings { aspect }, IndexProbe::Any(k)) if k.iter().all(key) => {
                (aspect, IndexQuery::Any(k.clone()))
            }
            (IndexPlan::Postings { aspect }, IndexProbe::Range(a, b)) if key(a) && key(b) => {
                (aspect, IndexQuery::Range(a.clone(), b.clone()))
            }
            (IndexPlan::Interval { aspect }, IndexProbe::Stab(p)) if key(p) => {
                (aspect, IndexQuery::Stab(p.clone()))
            }
            (
                IndexPlan::Spatial {
                    aspect,
                    field,
                    axes,
                },
                IndexProbe::Overlaps(area),
            ) => {
                let area = bounds(area, axes).ok_or_else(unsupported)?;
                exact = Some((field, axes, area));
                (
                    aspect,
                    IndexQuery::Spatial(grid(area).ok_or_else(unsupported)?),
                )
            }
            _ => return Err(unsupported()),
        };
        Ok(Self {
            aspect,
            query,
            exact,
        })
    }

    pub(crate) fn matches<E>(&self, row: &DisclosedEntity<E>) -> bool {
        let Some((field, axes, area)) = self.exact else {
            return true;
        };
        matches!(row.slots().get(field),Some(Some(DisclosedField::Value(value))) if bounds(value,axes).is_some_and(|found|overlaps(&found,&area)))
    }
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
