//! The one restricted field of a settled row. It is computed apart from the
//! row's existence, and a failure to compute it is disclosed under the same
//! policy as its value.

use crate::field::{__DerivedFieldMarker, decode_atomic, encode_atomic};
use crate::{
    field::FieldShape, Error, FieldType, NoRefusal, ProducerRefusal, ValueError, WorthBinaryValue,
};
use worth_value::ColumnReader;
use worth_value::ColumnWriter;
use worth_value::TypeFingerprint;
use worth_value::Value;

/// What a settled row's `detail` callback computes, read out of the field
/// the row declares.
#[diagnostic::on_unimplemented(
    message = "a restricted field of a settled row is a `Detailed<T, R>`",
    note = "its refusal is stored inside it, under the same policy"
)]
// v2-guard: law-trait
pub trait DetailPayload: 'static {
    type Computed: 'static;
    type Refusal: ProducerRefusal;
    /// The stored field for an answer or a refusal, `None` where the row has
    /// no such field.
    fn stored(answer: Result<Self::Computed, Self::Refusal>) -> Result<Option<Value>, Error>;
}

/// The row has no restricted field.
pub enum NoDetail {}
impl DetailPayload for NoDetail {
    type Computed = NoDetail;
    type Refusal = NoRefusal;
    fn stored(answer: Result<Self, NoRefusal>) -> Result<Option<Value>, Error> {
        match answer {
            Ok(never) => match never {},
            Err(never) => match never {},
        }
    }
}

/// A restricted field of a settled row. A reader without its right sees it
/// withheld, whether it was computed or not.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Detailed<T, R> {
    Computed(T),
    Failed(R),
}

impl<T: WorthBinaryValue + 'static, R: ProducerRefusal> DetailPayload for Detailed<T, R> {
    type Computed = T;
    type Refusal = R;
    fn stored(answer: Result<T, R>) -> Result<Option<Value>, Error> {
        encode_atomic(&answer.map_or_else(Self::Failed, Self::Computed)).map(Some)
    }
}

impl<T: WorthBinaryValue, R: WorthBinaryValue> WorthBinaryValue for Detailed<T, R> {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("worth.detailed", 2)
        .__derived_field("computed", T::FINGERPRINT)
        .__derived_field("failed", R::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 1;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), ValueError> {
        match self {
            Self::Computed(value) => {
                out.write_tag_u8(0);
                out.write(value)
            }
            Self::Failed(reason) => {
                out.write_tag_u8(1);
                out.write(reason)
            }
        }
    }
    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, ValueError> {
        match input.read_tag_u8()? {
            0 => Ok(Self::Computed(input.read()?)),
            1 => Ok(Self::Failed(input.read()?)),
            tag => Err(ValueError::UnknownTag { tag: tag.into() }),
        }
    }
}

impl<T: __DerivedFieldMarker, R: __DerivedFieldMarker> __DerivedFieldMarker for Detailed<T, R> {
    type Storage = crate::field::Ordinary;
    const CONTENT: crate::field::__DerivedLayout = T::CONTENT.combine(R::CONTENT);
}
impl<T, R> FieldType for Detailed<T, R>
where
    T: WorthBinaryValue + __DerivedFieldMarker,
    R: WorthBinaryValue + __DerivedFieldMarker,
{
    const SHAPE: FieldShape = FieldShape::atomic();
    const IDENTITY: TypeFingerprint = Self::FINGERPRINT;

    fn to_value(self) -> Result<Value, Error> {
        encode_atomic(&self)
    }
    fn from_value(value: &Value) -> Result<Self, Error> {
        decode_atomic(value)
    }
}
