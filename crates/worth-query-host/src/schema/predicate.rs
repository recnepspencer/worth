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
