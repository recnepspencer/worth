//! Axis-aligned boxes that a hierarchical-grid spatial index places.

use worth_value::{
    CanonicalF64, ColumnReader, ColumnWriter, TypeFingerprint, Value, WorthBinaryValue,
};

use super::{__DerivedFieldMarker, decode_atomic, encode_atomic, FieldShape, FieldType};
use crate::Error;

/// A closed axis-aligned box over `D` axes (1 to 3), with finite corners
/// and `min <= max` on every axis.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct SpatialBox<const D: usize> {
    min: [CanonicalF64; D],
    max: [CanonicalF64; D],
}

impl<const D: usize> SpatialBox<D> {
    const AXES: u8 = {
        assert!(D >= 1 && D <= 3, "a SpatialBox has 1, 2 or 3 axes");
        // `D` is at most 3, so its low byte is all of it.
        let [low, ..] = D.to_le_bytes();
        low
    };

    pub fn new(min: [f64; D], max: [f64; D]) -> Result<Self, Error> {
        let _ = Self::AXES;
        let admitted = min
            .iter()
            .zip(&max)
            .all(|(low, high)| low.is_finite() && high.is_finite() && low <= high);
        if !admitted {
            return Err(Error::Value(worth_value::Error::OutOfRange {
                what: "SpatialBox corners (finite, min <= max on every axis)",
            }));
        }
        // `-0.0 + 0.0` is `+0.0`: one zero, so equal boxes have equal bits
        // and `min <= max` also holds under the total order.
        let corner = |value: f64| CanonicalF64::from_f64(value + 0.0);
        Ok(Self {
            min: min.map(corner),
            max: max.map(corner),
        })
    }

    pub fn min(&self) -> [f64; D] {
        self.min.map(CanonicalF64::to_f64)
    }

    pub fn max(&self) -> [f64; D] {
        self.max.map(CanonicalF64::to_f64)
    }

    /// Whether the two closed boxes share at least one point.
    pub fn intersects(&self, other: &Self) -> bool {
        let below_other = self.min.iter().zip(&other.max);
        let above_other = other.min.iter().zip(&self.max);
        below_other
            .zip(above_other)
            .all(|((low, high), (other_low, other_high))| {
                low.to_f64() <= high.to_f64() && other_low.to_f64() <= other_high.to_f64()
            })
    }
}

impl<const D: usize> WorthBinaryValue for SpatialBox<D> {
    const REFERENCES: crate::References = crate::References::None;
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("worth.spatial_box", 1)
        .__derived_variant(u16::from_le_bytes([Self::AXES, 0]), "axes")
        .__derived_field("min", <[CanonicalF64; D]>::FINGERPRINT)
        .__derived_field("max", <[CanonicalF64; D]>::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 16 * D;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), worth_value::Error> {
        out.write(&self.min)?;
        out.write(&self.max)
    }

    /// Refuses corners `new` would refuse, so every decoded box is canonical.
    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, worth_value::Error> {
        let min: [CanonicalF64; D] = input.read()?;
        let max: [CanonicalF64; D] = input.read()?;
        let refused = worth_value::Error::NonCanonical {
            reason: "spatial box corners are not finite, ordered and free of -0.0",
        };
        let admitted = Self::new(min.map(CanonicalF64::to_f64), max.map(CanonicalF64::to_f64))
            .map_err(|_| refused.clone())?;
        if admitted.min != min || admitted.max != max {
            return Err(refused);
        }
        Ok(admitted)
    }
}

impl<const D: usize> __DerivedFieldMarker for SpatialBox<D> {}
impl<const D: usize> FieldType for SpatialBox<D> {
    const REFERENCE_CONTENT: crate::References = crate::References::None;
    const SHAPE: FieldShape = FieldShape::atomic().spatial(Self::AXES);
    const IDENTITY: TypeFingerprint = Self::FINGERPRINT;

    fn to_value(self) -> Result<Value, Error> {
        encode_atomic(&self)
    }

    fn from_value(value: &Value) -> Result<Self, Error> {
        decode_atomic(value)
    }
}
