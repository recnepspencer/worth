//! Spatial boxes as the integer grid a relational spatial index places:
//! each declared `SpatialBox<D>` widens outward to whole grid units on
//! every axis (missing axes are `0..=0`), so the grid answers a superset
//! that the exact box test then narrows.

use worth_query_decl::{decode_atomic, SpatialBox};
use worth_relational::Aabb;
use worth_value::Value;

/// Grid coordinates stay inside the spatial index's range.
const LIMIT: f64 = (1u64 << 30) as f64 - 1.0;

/// The `[min, max]` corners of an encoded `SpatialBox` of `axes` axes,
/// padded to three axes.
pub(crate) fn bounds(value: &Value, axes: u8) -> Option<([f64; 3], [f64; 3])> {
    fn padded<const D: usize>(value: &Value) -> Option<([f64; 3], [f64; 3])> {
        let area: SpatialBox<D> = decode_atomic(value).ok()?;
        let (mut min, mut max) = ([0.0; 3], [0.0; 3]);
        min[..D].copy_from_slice(&area.min());
        max[..D].copy_from_slice(&area.max());
        Some((min, max))
    }
    match axes {
        1 => padded::<1>(value),
        2 => padded::<2>(value),
        3 => padded::<3>(value),
        _ => None,
    }
}

/// Whether two closed boxes share a point.
pub(crate) fn overlaps(a: &([f64; 3], [f64; 3]), b: &([f64; 3], [f64; 3])) -> bool {
    (0..3).all(|axis| a.0[axis] <= b.1[axis] && b.0[axis] <= a.1[axis])
}

/// The grid box covering `bounds`.
pub(crate) fn grid((min, max): ([f64; 3], [f64; 3])) -> Option<Aabb> {
    let clamp = |value: f64| value.clamp(-LIMIT, LIMIT) as i64;
    Aabb::new(min.map(|v| clamp(v.floor())), max.map(|v| clamp(v.ceil()))).ok()
}

/// The six `Int` corners the derived spatial aspect stores.
pub(crate) fn corners(value: &Value, axes: u8) -> Option<Vec<Value>> {
    let grid = grid(bounds(value, axes)?)?;
    Some(
        grid.min()
            .into_iter()
            .chain(grid.max())
            .map(Value::Int)
            .collect(),
    )
}
