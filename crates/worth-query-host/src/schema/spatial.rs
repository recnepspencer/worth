//! Pad absent axes with zero and use the same closed cover for postings and probes.

use worth_query_decl::{decode_atomic, SpatialBox};
use worth_relational::Aabb;
use worth_value::Value;

/// The `[min, max]` corners of an encoded `SpatialBox` of `axes` axes,
/// padded to three axes.
pub(crate) fn bounds(value: &Value, axes: u8) -> Option<([f64; 3], [f64; 3])> {
    fn padded<const D: usize>(value: &Value) -> Option<([f64; 3], [f64; 3])> {
        let area: SpatialBox<D> = decode_atomic(value).ok()?;
        let pad =
            |point: [f64; D]| std::array::from_fn(|i| point.get(i).copied().unwrap_or_default());
        Some((pad(area.min()), pad(area.max())))
    }
    match axes {
        1 => padded::<1>(value),
        2 => padded::<2>(value),
        3 => padded::<3>(value),
        _ => None,
    }
}

/// The grid box covering `bounds`.
pub(crate) fn grid((min, max): ([f64; 3], [f64; 3])) -> Option<Aabb> {
    Aabb::quantize(min, max)
}

/// `bounds` with every side moved out by `pad`. A sum no float holds is
/// rounded outward, so a box closer than the pad is never missed; an exact
/// one is kept, so a box beyond it is never met.
pub(crate) fn grown((min, max): ([f64; 3], [f64; 3]), pad: f64) -> ([f64; 3], [f64; 3]) {
    // Adds exactly: the rounded sum and what rounding dropped from it.
    let add = |a: f64, b: f64| {
        let sum = a + b;
        let kept = sum - a;
        (sum, (a - (sum - kept)) + (b - kept))
    };
    let low = min.map(|side| match add(side, -pad) {
        (sum, dropped) if dropped < 0.0 => sum.next_down().max(f64::MIN),
        (sum, _) => sum.max(f64::MIN),
    });
    let high = max.map(|side| match add(side, pad) {
        (sum, dropped) if dropped > 0.0 => sum.next_up().min(f64::MAX),
        (sum, _) => sum.min(f64::MAX),
    });
    (low, high)
}

/// Six grid coordinates followed by the optional equality key.
/// An absent source contributes no posting.
pub(super) fn corners(parts: Vec<Option<Value>>, axes: u8) -> Option<Vec<Value>> {
    let mut parts = parts.into_iter();
    let grid = grid(bounds(&parts.next()??, axes)?)?;
    Some(
        grid.min()
            .into_iter()
            .chain(grid.max())
            .map(Value::Int)
            .chain(parts.collect::<Option<Vec<_>>>()?)
            .collect(),
    )
}

/// Exact refinement, shared by direct probes, transition gates and queries.
pub(crate) struct Window {
    pub(super) field: usize,
    pub(super) axes: u8,
    pub(super) partition: Option<usize>,
    pub(super) area: ([f64; 3], [f64; 3]),
    pub(super) key: Vec<u8>,
}

impl Window {
    pub(crate) fn unpartitioned(field: usize, axes: u8, area: ([f64; 3], [f64; 3])) -> Self {
        Self {
            field,
            axes,
            partition: None,
            area,
            key: Vec::new(),
        }
    }

    pub(crate) fn admits<'a>(&self, value: impl Fn(usize) -> Option<&'a Value>) -> bool {
        let found_key = match self.partition {
            Some(at) => value(at).and_then(Value::ordered_key),
            None => Some(Vec::new()),
        };
        found_key.is_some_and(|key| {
            value(self.field)
                .and_then(|v| bounds(v, self.axes))
                .is_some_and(|found| {
                    worth_relational::IndexQuery::overlaps((&self.key, &self.area), (&key, &found))
                })
        })
    }
}

impl Window {
    pub(crate) fn field(&self) -> usize {
        self.field
    }
    pub(crate) fn axes(&self) -> u8 {
        self.axes
    }
    pub(crate) fn partition(&self) -> Option<usize> {
        self.partition
    }
}
