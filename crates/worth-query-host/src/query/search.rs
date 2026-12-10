//! BM25 search and index probes through declared indexes.

use worth_authz::DisclosedField;
use worth_value::{CanonicalF64, Value};

use super::entities;
use crate::disclose::{disclose_row, DisclosedEntity, Pinned};
use crate::schema::{bounds, grid, overlaps, IndexPlan};
use crate::Error;

/// A probe of a declared postings or interval index.
#[derive(Clone, Debug)]
pub enum Probe {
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
    /// `SpatialBox` ([`Probe::overlapping`]).
    Overlaps(Value),
}

impl Probe {
    /// Rows of a spatial index whose box meets `area`.
    pub fn overlapping<const D: usize>(
        area: worth_query_decl::SpatialBox<D>,
    ) -> Result<Self, Error> {
        Ok(Self::Overlaps(worth_query_decl::FieldType::to_value(area)?))
    }
}

/// One search hit: the row as disclosed and its BM25 score.
pub struct Ranked<E> {
    pub(crate) row: DisclosedEntity<E>,
    pub(crate) score: CanonicalF64,
}

impl<E> Ranked<E> {
    pub fn row(&self) -> &DisclosedEntity<E> {
        &self.row
    }

    pub fn score(&self) -> CanonicalF64 {
        self.score
    }
}

/// The `limit` best rows of a declared BM25 index for `terms`, in its
/// declared rank order. Only fields the reader may see feed the terms and
/// corpus statistics, so the ranking itself discloses nothing hidden.
pub(crate) fn search<E>(
    pinned: &Pinned,
    index: &'static str,
    terms: &[&str],
    limit: usize,
) -> Result<Vec<Ranked<E>>, Error> {
    let lowered = pinned.core.lowered.index(index)?;
    let IndexPlan::Text { aspect, rank } = lowered.plan else {
        return Err(Error::unsupported(
            index,
            "only a BM25 index answers a ranked search",
        ));
    };
    let layout = pinned.core.lowered.layout(lowered.table)?;
    let terms: Vec<String> = terms.iter().map(|term| term.to_lowercase()).collect();
    let terms: Vec<&str> = terms.iter().map(String::as_str).collect();
    let mut hits = Vec::new();
    for hit in pinned.view()?.rank(aspect, &terms, limit)? {
        let entity = hit.row().entity();
        if let Some((_, slots)) = disclose_row(&*pinned.view()?, layout, entity)? {
            hits.push(Ranked {
                row: DisclosedEntity::new(entity, slots),
                score: hit.score(),
            });
        }
    }
    if let worth_query_decl::RankOrder::RelevanceThen { field } = rank {
        let field = usize::from(field);
        hits.sort_by(|left, right| {
            // A field past the row's slots reads as absent; the rank field
            // is declared on the row, so that branch is dead.
            let key = |hit: &Ranked<E>| {
                super::order::KeySlot::of(hit.row.slots().get(field).and_then(Option::as_ref))
            };
            right.score.cmp(&left.score).then_with(|| {
                let (l, r) = (key(left), key(right));
                super::order::compare_positions(
                    &[(0, worth_authz::SortDirection::Ascending)],
                    &(vec![l], left.row.entity()),
                    &(vec![r], right.row.entity()),
                )
            })
        });
    }
    Ok(hits)
}

/// The rows a declared postings, interval or spatial index answers for
/// `probe`, in entity order.
pub(crate) fn probe<E>(
    pinned: &Pinned,
    index: &'static str,
    probe: &Probe,
) -> Result<Vec<DisclosedEntity<E>>, Error> {
    let lowered = pinned.core.lowered.index(index)?;
    let layout = pinned.core.lowered.layout(lowered.table)?;
    let view = &*pinned.view()?;
    let ids = match (lowered.plan, probe) {
        (IndexPlan::Postings { aspect }, Probe::Exact(key)) => view.probe_exact(aspect, key)?,
        (IndexPlan::Postings { aspect }, Probe::All(keys)) => view.probe_and(aspect, keys)?,
        (IndexPlan::Postings { aspect }, Probe::Any(keys)) => view.probe_or(aspect, keys)?,
        (IndexPlan::Postings { aspect }, Probe::Range(low, high)) => {
            view.probe_range(aspect, low, high)?
        }
        (IndexPlan::Interval, Probe::Stab(point)) => view.stab(layout.row, point)?,
        (
            IndexPlan::Spatial {
                aspect,
                field,
                axes,
            },
            Probe::Overlaps(area),
        ) => return overlapping(pinned, layout, (aspect, field, axes), area),
        _ => {
            return Err(Error::unsupported(
                index,
                "the probe does not fit the declared index kind",
            ))
        }
    };
    entities(pinned, layout, ids)
}

/// The grid candidates of a spatial index narrowed by the exact test on the
/// box each reader observes; a withheld box never matches.
fn overlapping<E>(
    pinned: &Pinned,
    layout: &crate::schema::EntityLayout,
    (aspect, field, axes): (worth_id::SchemaAspectId, usize, u8),
    area: &Value,
) -> Result<Vec<DisclosedEntity<E>>, Error> {
    let refused = Error::unsupported("probe", "the area is not a box of the index's axes");
    let area = bounds(area, axes).ok_or(refused)?;
    let Some(cells) = grid(area) else {
        return Ok(Vec::new());
    };
    let rows = entities(pinned, layout, pinned.view()?.spatial(aspect, &cells)?)?;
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
