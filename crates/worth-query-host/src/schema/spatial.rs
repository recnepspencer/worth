//! Spatial boxes as the integer grid a relational spatial index places:
//! each declared `SpatialBox<D>` widens outward to whole grid units on
//! every axis (missing axes are `0..=0`), so the grid answers a superset
//! that the exact box test then narrows.

use worth_query_decl::{decode_atomic, SpatialBox};
use worth_relational::Aabb;
use worth_value::Value;

/// Grid coordinates stay inside the spatial index's range: `2^30 - 1`.
const LIMIT: f64 = 1_073_741_823.0;

/// The `[min, max]` corners of an encoded `SpatialBox` of `axes` axes,
/// padded to three axes.
pub(crate) fn bounds(value: &Value, axes: u8) -> Option<([f64; 3], [f64; 3])> {
    fn padded<const D: usize>(value: &Value) -> Option<([f64; 3], [f64; 3])> {
        let area: SpatialBox<D> = decode_atomic(value).ok()?;
        let (mut min, mut max) = ([0.0; 3], [0.0; 3]);
        min.iter_mut()
            .zip(area.min())
            .for_each(|(slot, at)| *slot = at);
        max.iter_mut()
            .zip(area.max())
            .for_each(|(slot, at)| *slot = at);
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
    let axes = |corners: &([f64; 3], [f64; 3])| corners.0.into_iter().zip(corners.1);
    axes(a)
        .zip(axes(b))
        .all(|((a_min, a_max), (b_min, b_max))| a_min <= b_max && b_min <= a_max)
}

/// The grid box covering `bounds`.
pub(crate) fn grid((min, max): ([f64; 3], [f64; 3])) -> Option<Aabb> {
    let clamp = |value: f64| whole(value.clamp(-LIMIT, LIMIT));
    Aabb::new(min.map(|v| clamp(v.floor())), max.map(|v| clamp(v.ceil()))).ok()
}

/// `value`, a whole number of grid units within `LIMIT` (or NaN), as the
/// integer it is: bit for bit what a float-to-integer cast reads, NaN as
/// zero, and a fraction (never present here) truncated toward zero.
fn whole(value: f64) -> i64 {
    const FRACTION_BITS: u64 = 52;
    const BIAS: u64 = 1023;
    let bits = value.to_bits();
    let exponent = (bits >> FRACTION_BITS) & 0x7FF;
    if value.is_nan() || exponent < BIAS {
        return 0;
    }
    let fraction = (bits & ((1 << FRACTION_BITS) - 1)) | (1 << FRACTION_BITS);
    // Within `LIMIT` the exponent is under 30, so nothing saturates.
    let magnitude = FRACTION_BITS
        .checked_sub(exponent - BIAS)
        .map_or(i64::MAX, |drop| {
            i64::try_from(fraction >> drop).unwrap_or(i64::MAX)
        });
    match value.is_sign_negative() {
        true => -magnitude,
        false => magnitude,
    }
}

/// The six `Int` corners the derived spatial aspect stores.
pub(super) fn corners(value: &Value, axes: u8) -> Option<Vec<Value>> {
    let grid = grid(bounds(value, axes)?)?;
    Some(
        grid.min()
            .into_iter()
            .chain(grid.max())
            .map(Value::Int)
            .collect(),
    )
}
