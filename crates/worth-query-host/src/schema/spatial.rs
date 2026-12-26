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
