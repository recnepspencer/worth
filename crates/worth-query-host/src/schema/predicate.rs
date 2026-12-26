//! One probe contract for pins, ordered prefixes and transition gates.
use super::{bounds, grid, IndexPlan};
use crate::Error;
use worth_id::SchemaAspectId;
use worth_query_decl::IndexProbe;
use worth_relational::IndexQuery;
use worth_value::Value;
/// One physical lookup, followed for a spatial index by exact refinement.
pub(crate) struct Predicate {
    pub(crate) aspect: SchemaAspectId,
    pub(crate) query: IndexQuery,
    exact: Option<(usize, u8, Option<usize>)>,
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
                "use a probe supported by this index and match every operand to the declared key type",
            )
        };

        let mut exact = None;
        let (aspect, query) = match (plan, probe) {
            (IndexPlan::Postings { aspect, key }, IndexProbe::Exact(k)) if key.accepts_key(k) => {
                (aspect, IndexQuery::Exact(k.clone()))
            }
            (IndexPlan::Postings { aspect, key }, IndexProbe::All(k))
                if k.iter().all(|v| key.accepts_key(v)) =>
            {
                (aspect, IndexQuery::All(k.clone()))
            }
            (IndexPlan::Postings { aspect, key }, IndexProbe::Any(k))
                if k.iter().all(|v| key.accepts_key(v)) =>
            {
                (aspect, IndexQuery::Any(k.clone()))
            }
            (IndexPlan::Postings { aspect, key }, IndexProbe::Range(a, b))
                if key.accepts_key(a) && key.accepts_key(b) =>
            {
                (aspect, IndexQuery::Range(a.clone(), b.clone()))
            }
            (
                IndexPlan::Ordered {
                    aspect,
                    row,
                    fields,
                    ..
                },
                IndexProbe::Predecessor {
                    key,
                    lower: end,
                    inclusive,
                }
                | IndexProbe::Successor {
                    key,
                    upper: end,
                    inclusive,
                },
            ) => {
                let encode = |parts: &[Value]| {
                    if fields.len() != parts.len()
                        || !fields.iter().zip(parts).all(|(&at, value)| {
                            row.get(usize::from(at))
                                .is_some_and(|f| f.shape().accepts_key(value))
                        })
                    {
                        return Err(unsupported());
                    }
                    super::projection::ordered_value(parts)
                        .and_then(|v| v.ordered_key())
                        .ok_or_else(unsupported)
                };
                (
                    aspect,
                    IndexQuery::Neighbor {
                        key: encode(key)?,
                        end: end.as_deref().map(encode).transpose()?,
                        predecessor: matches!(probe, IndexProbe::Predecessor { .. }),
                        inclusive: *inclusive,
                    },
                )
            }
            (IndexPlan::Interval { aspect, key }, IndexProbe::Stab(p)) if key.accepts_key(p) => {
                (aspect, IndexQuery::Stab(p.clone()))
            }
            (
                IndexPlan::Spatial {
                    aspect,
                    field,
                    axes,
                    partition,
                },
                probe,
            ) => {
                let (area, key) = match (partition, probe) {
                    (None, IndexProbe::Overlaps(area)) => (area, Vec::new()),
                    (Some((_, shape)), IndexProbe::OverlapsIn(key, area))
                        if shape.accepts_key(key) =>
                    {
                        (area, key.ordered_key().ok_or_else(unsupported)?)
                    }
                    _ => return Err(unsupported()),
                };
                let area = bounds(area, axes).ok_or_else(unsupported)?;
                exact = Some((field, axes, partition.map(|p| p.0)));
                (
                    aspect,
                    IndexQuery::Overlap(grid(area).ok_or_else(unsupported)?, area, key),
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

    pub(crate) fn matches<'a>(&self, value: impl Fn(usize) -> Option<&'a Value>) -> bool {
        let (Some((field, axes, partition)), IndexQuery::Overlap(_, area, key)) =
            (self.exact, &self.query)
        else {
            return true;
        };
        let found_key = match partition {
            Some(at) => value(at).and_then(Value::ordered_key),
            None => Some(Vec::new()),
        };
        found_key.is_some_and(|found_key| {
            value(field)
                .and_then(|v| bounds(v, axes))
                .is_some_and(|found| IndexQuery::overlaps((key, area), (&found_key, &found)))
        })
    }
}
