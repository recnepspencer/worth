//! A query's bound access plan over the physical indexes: the keys one
//! ordered tree is read by, a spatial probe, or the selector that routes a
//! live run. Which one is the plan's choice, made in `worth-query-decl`.

use std::ops::Bound;

use worth_authz::{SortDirection, SortKey};
use worth_id::{EntityId, SchemaAspectId};
use worth_query_decl::{
    IndexListing, IndexProbe, ListedOrder, QueryAccess, QueryBound, QuerySource, ValueRange,
};
use worth_relational::{IndexQuery, Selector};
use worth_value::{InlineBytes, KeyRange, Value};

use super::QueryPlan;
use crate::home::Core;
use crate::schema::{bounds, ordered_value, EntityLayout, IndexPlan, Predicate};
use crate::Error;

/// More alternatives than this route by the range around them all.
const ROUTED_POINTS: usize = 64;

/// The selector routing commits to a live run of `access`; `None` when
/// nothing bounds the rows it admits.
pub(super) fn selector(
    core: &Core,
    layout: &EntityLayout,
    access: &QueryAccess,
) -> Result<Option<Selector>, Error> {
    match access.route() {
        None => Ok(None),
        Some(QueryBound::Keys { field, ranges }) => {
            let around;
            let ranges = match ranges.as_slice() {
                [(low, _), .., (_, high)] if ranges.len() > ROUTED_POINTS => {
                    around = [(low.clone(), high.clone())];
                    &around[..]
                }
                all => all,
            };
            let keys: Option<Vec<_>> = ranges.iter().map(KeyRange::of).collect();
            let aspect = layout.aspect_of(*field)?;
            Ok(keys.map(|ranges| Selector::Keys {
                aspect,
                field: 0,
                ranges,
            }))
        }
        Some(QueryBound::Area {
            field,
            partition,
            window,
        }) => {
            let by = partition.as_ref().map(|(key, _)| *key);
            let grid = core
                .lowered
                .indexes_on(layout.table)
                .find_map(|(_, index)| {
                    let IndexPlan::Spatial {
                        aspect,
                        field: on,
                        partition,
                        axes,
                    } = index.plan
                    else {
                        return None;
                    };
                    (on == *field && partition.map(|(key, _)| key) == by).then_some((aspect, axes))
                });
            Ok(grid.and_then(|(aspect, axes)| {
                let (low, high) = bounds(window, axes)?;
                let fixed = partition.as_ref().and_then(|(_, value)| value.as_ref());
                Some(Selector::Area {
                    aspect,
                    partition: fixed.and_then(Value::ordered_key),
                    corners: Box::new((low.map(f64::to_bits), high.map(f64::to_bits))),
                })
            }))
        }
    }
}

/// Where a call reads its candidate rows.
pub(super) enum RowSource {
    Table,
    Spatial {
        index: &'static str,
        predicate: Predicate,
        derived: bool,
    },
    Listed {
        index: &'static str,
        keys: ListedKeys,
        derived: bool,
    },
}

/// The keys of one ordered tree a call reads.
pub(super) struct ListedKeys {
    pub(super) aspect: SchemaAspectId,
    listing: IndexListing,
}

impl RowSource {
    pub(super) fn of(
        core: &Core,
        layout: &EntityLayout,
        access: &QueryAccess,
    ) -> Result<Self, Error> {
        Ok(match access.source() {
            QuerySource::Scan => Self::Table,
            QuerySource::Spatial {
                index,
                partition,
                window,
            } => {
                let probe = match partition {
                    Some(key) => IndexProbe::OverlapsIn(key.clone(), window.clone()),
                    None => IndexProbe::Overlaps(window.clone()),
                };
                let lowered = core.lowered.index(index)?;
                Self::Spatial {
                    index,
                    predicate: Predicate::new(index, lowered.plan, &probe)?,
                    derived: lowered.derived_input,
                }
            }
            QuerySource::Ordered { index, listing } => {
                let lowered = core.lowered.index(index)?;
                let IndexPlan::Ordered {
                    leading: Some(first),
                    aspect,
                    ..
                } = lowered.plan
                else {
                    return Err(Error::unsupported(
                        index,
                        "only an open ordered index lists rows",
                    ));
                };
                let aspect = match listing.is_whole_key() {
                    true => aspect,
                    false => layout.aspect_of(first)?,
                };
                let listing = listing.clone();
                Self::Listed {
                    index,
                    keys: ListedKeys { aspect, listing },
                    derived: lowered.derived_input,
                }
            }
        })
    }

    /// What decided a page read through this source, over `ranges` of its
    /// keys. An index of derived values settles after an attempt's writes,
    /// so an attempt records the rows themselves instead.
    pub(super) fn read(self, ranges: Option<Vec<KeyRange>>) -> PageRead {
        match (self, ranges) {
            (
                Self::Spatial {
                    predicate,
                    derived: false,
                    ..
                },
                _,
            ) => PageRead::Answered(predicate.aspect, predicate.query),
            (
                Self::Listed {
                    keys,
                    derived: false,
                    ..
                },
                Some(ranges),
            ) => PageRead::Listed(keys.aspect, ranges),
            _ => PageRead::Table,
        }
    }

    pub(super) fn plan(&self) -> QueryPlan {
        match *self {
            Self::Table => QueryPlan::Scan,
            Self::Spatial { index, .. } => QueryPlan::Spatial { index },
            Self::Listed { index, .. } => QueryPlan::Ordered { index },
        }
    }
}

impl ListedKeys {
    pub(super) fn order(&self) -> Option<&ListedOrder> {
        self.listing.order()
    }

    pub(super) fn reversed(&self) -> bool {
        (self.order()).is_some_and(|order| order.direction() == SortDirection::Descending)
    }

    /// The entry of the row at `position` in the query's order, when the
    /// listing is that whole order.
    pub(super) fn entry(&self, position: &SortKey) -> Option<(Vec<u8>, EntityId)> {
        let order = self.order().filter(|order| order.is_exact())?;
        let mut parts = self.listing.prefix().to_vec();
        for &at in order.keys() {
            parts.push(position.value(at)?.clone());
        }
        let key = ordered_value(&parts)?.ordered_key()?;
        Some((key, position.entity()))
    }

    /// The key ranges to list, ascending and disjoint, leaving out keys
    /// before those of the row at `after` in the listing's own order.
    /// `None` when no key of the index can hold a bound.
    pub(super) fn ranges(&self, after: Option<&SortKey>) -> Option<Vec<KeyRange>> {
        let mut ranges = self.values()?;
        if let (Some(after), Some(order)) = (after, self.order()) {
            let mut parts = self.listing.prefix().to_vec();
            parts.extend(
                order
                    .keys()
                    .iter()
                    .map_while(|&at| after.value(at).cloned()),
            );
            let from = match self.listing.is_whole_key() {
                true => within(&joined(&parts)?)?,
                false => {
                    let key = parts.first()?;
                    (Bound::Included(key.clone()), Bound::Included(key.clone()))
                }
            };
            for range in &mut ranges {
                match order.direction() {
                    SortDirection::Ascending => clip_low(&mut range.0, &from.0),
                    SortDirection::Descending => clip_high(&mut range.1, &from.1),
                }
            }
            ranges.retain(|(low, high)| !crossed(low, high));
        }
        ranges.iter().map(KeyRange::of).collect()
    }

    /// The listed ranges as values of the tree: a field's own, or the
    /// joined encodings of a whole key's parts.
    fn values(&self) -> Option<Vec<ValueRange>> {
        let (prefix, ranges) = (self.listing.prefix(), self.listing.ranges());
        if !self.listing.is_whole_key() {
            return Some(match (prefix, ranges) {
                ([key, ..], _) => {
                    vec![(Bound::Included(key.clone()), Bound::Included(key.clone()))]
                }
                ([], Some(ranges)) => ranges.to_vec(),
                ([], None) => vec![(Bound::Unbounded, Bound::Unbounded)],
            });
        }
        let prefix = joined(prefix)?;
        let whole = within(&prefix)?;
        let Some(ranges) = ranges else {
            return Some(vec![whole]);
        };
        // Every key beginning with a part lies between the part's encoding
        // and the least bytes past every extension of it.
        let part = |value: &Value| {
            let mut key = prefix.clone();
            key.extend(value.ordered_key()?);
            within(&key)
        };
        (ranges.iter())
            .map(|(low, high)| {
                let low = match low {
                    Bound::Included(value) => part(value)?.0,
                    Bound::Excluded(value) => match part(value)?.1 {
                        Bound::Excluded(past) => Bound::Included(past),
                        other @ (Bound::Included(_) | Bound::Unbounded) => other,
                    },
                    Bound::Unbounded => whole.0.clone(),
                };
                let high = match high {
                    Bound::Included(value) => part(value)?.1,
                    Bound::Excluded(value) => match part(value)?.0 {
                        Bound::Included(first) => Bound::Excluded(first),
                        other @ (Bound::Excluded(_) | Bound::Unbounded) => other,
                    },
                    Bound::Unbounded => whole.1.clone(),
                };
                Some((low, high))
            })
            .collect()
    }
}

/// The joined encodings of `parts`, as a whole key of an index holds them.
fn joined(parts: &[Value]) -> Option<Vec<u8>> {
    let mut key = Vec::new();
    for part in parts {
        key.extend(part.ordered_key()?);
    }
    Some(key)
}

/// The keys beginning with `prefix`.
fn within(prefix: &[u8]) -> Option<ValueRange> {
    let bytes = |bytes: Vec<u8>| InlineBytes::try_new(bytes).ok().map(Value::Bytes);
    let mut past = prefix.to_vec();
    while past.last() == Some(&u8::MAX) {
        past.pop();
    }
    let high = match past.last_mut() {
        Some(last) => {
            *last = last.saturating_add(1);
            Bound::Excluded(bytes(past)?)
        }
        None => Bound::Unbounded,
    };
    let low = match prefix {
        [] => Bound::Unbounded,
        some => Bound::Included(bytes(some.to_vec())?),
    };
    Some((low, high))
}

fn key_of(bound: &Bound<Value>) -> Option<Vec<u8>> {
    match bound {
        Bound::Included(value) | Bound::Excluded(value) => value.ordered_key(),
        Bound::Unbounded => None,
    }
}

/// Raises `low` to `floor` when it reaches below it.
fn clip_low(low: &mut Bound<Value>, floor: &Bound<Value>) {
    if key_of(low) < key_of(floor) {
        *low = floor.clone();
    }
}

/// Lowers `high` to `ceiling` when it reaches past it.
fn clip_high(high: &mut Bound<Value>, ceiling: &Bound<Value>) {
    let Some(most) = key_of(ceiling) else {
        return;
    };
    if key_of(high).is_none_or(|key| key > most) {
        *high = ceiling.clone();
    }
}

/// Whether no key lies between `low` and `high`.
fn crossed(low: &Bound<Value>, high: &Bound<Value>) -> bool {
    match (key_of(low), key_of(high)) {
        (Some(least), Some(most)) => {
            let closed = matches!((low, high), (Bound::Included(_), Bound::Included(_)));
            least > most || (least == most && !closed)
        }
        _ => false,
    }
}

/// What of the branch decided a page, for an attempt to record.
pub(crate) enum PageRead {
    /// Every row of the entity.
    Table,
    /// The rows an ordered index lists in these ranges.
    Listed(SchemaAspectId, Vec<KeyRange>),
    /// The rows a spatial index answers.
    Answered(SchemaAspectId, IndexQuery),
}
