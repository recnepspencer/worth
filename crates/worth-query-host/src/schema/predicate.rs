//! One probe contract for pins, ordered prefixes and transition gates.
use super::{bounds, grid, overlaps, IndexPlan};
use crate::Error;
use worth_id::SchemaAspectId;
use worth_query_decl::IndexProbe;
use worth_relational::IndexQuery;
use worth_value::Value;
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
                },
                IndexProbe::Overlaps(area),
            ) => {
                let area = bounds(area, axes).ok_or_else(unsupported)?;
                exact = Some((field, axes, area));
                (
                    aspect,
                    IndexQuery::Overlap(grid(area).ok_or_else(unsupported)?, area),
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

    pub(crate) fn matches<'a>(&self, value: impl FnOnce(usize) -> Option<&'a Value>) -> bool {
        let Some((field, axes, area)) = self.exact else {
            return true;
        };
        value(field)
            .and_then(|v| bounds(v, axes))
            .is_some_and(|found| overlaps(&found, &area))
    }
}
