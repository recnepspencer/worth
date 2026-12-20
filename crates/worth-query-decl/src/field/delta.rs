//! Values whose concurrent changes add instead of conflicting.

use worth_value::{ColumnReader, ColumnWriter, Decimal, TypeFingerprint, Value, WorthBinaryValue};

use worth_value::MergeLaw;

use super::{__DerivedFieldMarker, FieldShape, FieldType};
use crate::Error;

/// An exact number whose deltas commute: two branches that each add to the
/// same value both land on merge.
// v2-guard: law-trait
pub trait Summand: FieldType + Copy + Ord + WorthBinaryValue {}

impl Summand for i64 {}
impl Summand for Decimal {}

/// A total merged by summing each side's signed delta from the merge base,
/// never by picking one side.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct DeltaSum<T>(T);

/// An integer count merged by summing deltas.
pub type Counter = DeltaSum<i64>;

impl<T: Summand> DeltaSum<T> {
    pub const fn new(total: T) -> Self {
        Self(total)
    }

    pub fn total(self) -> T {
        self.0
    }
}

impl<T: Summand> WorthBinaryValue for DeltaSum<T> {
    const REFERENCES: crate::References = crate::References::None;
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("worth.delta_sum", 1)
        .__derived_field("total", T::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = T::MIN_WIRE_BYTES;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), worth_value::Error> {
        out.write(&self.0)
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, worth_value::Error> {
        input.read().map(Self)
    }
}

impl<T> __DerivedFieldMarker for DeltaSum<T> {}
/// Stored as the summand's own kind; it is never a key, since a total that
/// merges by addition cannot promise uniqueness or a stable position.
impl<T: Summand> FieldType for DeltaSum<T> {
    const REFERENCE_CONTENT: crate::References = crate::References::None;
    const SHAPE: FieldShape = FieldShape::stored(T::SHAPE.kind()).merged(MergeLaw::DeltaSum);
    const IDENTITY: TypeFingerprint = Self::FINGERPRINT;

    fn to_value(self) -> Result<Value, Error> {
        self.0.to_value()
    }

    fn from_value(value: &Value) -> Result<Self, Error> {
        T::from_value(value).map(Self)
    }
}
