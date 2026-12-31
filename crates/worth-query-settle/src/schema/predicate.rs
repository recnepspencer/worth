//! One probe contract for pins, ordered prefixes and transition gates.
use super::spatial::Window;
use super::{bounds, grid, IndexPlan};
use crate::Error;
use worth_id::SchemaAspectId;
use worth_query_decl::lowering::RawIndexProbe;
use worth_relational::{IndexQuery, Selector};
use worth_value::Value;
/// One physical lookup, followed for a spatial index by exact refinement.
pub struct Predicate {
    pub(super) aspect: SchemaAspectId,
    pub(super) query: IndexQuery,
    pub(super) window: Option<Window>,
}

impl Predicate {
    pub fn into_region(self) -> Option<(Vec<u8>, ([f64; 3], [f64; 3]))> {
        self.window.map(|w| (w.key, w.area))
    }
    pub(super) fn new(
        index: &'static str,
        plan: IndexPlan,
        probe: &RawIndexProbe,
    ) -> Result<Self, Error> {
        let unsupported = || {
            Error::unsupported(
                index,
                "use a probe supported by this index and match every operand to the declared key type",
            )
        };

        let mut window = None;
        let (aspect, query) = match (plan, probe) {
            (IndexPlan::Postings { aspect, key }, RawIndexProbe::Exact(k))
                if key.accepts_key(k) =>
            {
                (aspect, IndexQuery::Exact(k.clone()))
            }
            (IndexPlan::Postings { aspect, key }, RawIndexProbe::All(k))
                if k.iter().all(|v| key.accepts_key(v)) =>
            {
                (aspect, IndexQuery::All(k.clone()))
            }
            (IndexPlan::Postings { aspect, key }, RawIndexProbe::Any(k))
                if k.iter().all(|v| key.accepts_key(v)) =>
            {
                (aspect, IndexQuery::Any(k.clone()))
            }
            (IndexPlan::Postings { aspect, key }, RawIndexProbe::Range(a, b))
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
                RawIndexProbe::Predecessor {
                    key,
                    lower: end,
                    inclusive,
                }
                | RawIndexProbe::Successor {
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
                        predecessor: matches!(probe, RawIndexProbe::Predecessor { .. }),
                        inclusive: *inclusive,
                    },
                )
            }
            (IndexPlan::Interval { aspect, key }, RawIndexProbe::Stab(p)) if key.accepts_key(p) => {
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
                    (None, RawIndexProbe::Overlaps(area)) => (area, Vec::new()),
                    (Some((_, shape)), RawIndexProbe::OverlapsIn(key, area))
                        if shape.accepts_key(key) =>
                    {
                        (area, key.ordered_key().ok_or_else(unsupported)?)
                    }
                    _ => return Err(unsupported()),
                };
                let area = bounds(area, axes).ok_or_else(unsupported)?;
                window = Some(Window {
                    field,
                    axes,
                    partition: partition.map(|p| p.0),
                    area,
                    key: key.clone(),
                });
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
            window,
        })
    }
    /// The selector a live run of a spatial lookup is routed by.
    pub fn selector(&self) -> Option<Selector> {
        let window = self.window.as_ref()?;
        let (low, high) = window.area;
        Some(Selector::Area {
            aspect: self.aspect,
            partition: window.partition.map(|_| window.key.clone()),
            corners: Box::new((low.map(f64::to_bits), high.map(f64::to_bits))),
        })
    }
}

impl Predicate {
    pub fn aspect(&self) -> SchemaAspectId {
        self.aspect
    }
    pub fn into_query(self) -> IndexQuery {
        self.query
    }
    pub fn query(&self) -> &IndexQuery {
        &self.query
    }
    pub fn window(&self) -> Option<&Window> {
        self.window.as_ref()
    }
}
