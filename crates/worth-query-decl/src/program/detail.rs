//! The one restricted field of a settled row. It is computed apart from the
//! row's existence, and a failure to compute it is disclosed under the same
//! policy as its value.

use crate::field::{__DerivedFieldMarker, decode_atomic, encode_atomic};
use crate::{
    ColumnReader, ColumnWriter, Error, FieldShape, FieldType, TypeFingerprint, Value, ValueError,
    WorthBinaryValue,
};

/// What a settled row's `detail` callback computes.
// v2-guard: law-trait
pub trait DetailPayload: Sized + 'static {
    /// The stored field for an answer or a refusal, `None` where the row has
    /// no such field.
    fn stored(answer: Result<Self, String>) -> Result<Option<Value>, Error>;
}

/// The row has no restricted field.
pub enum NoDetail {}
impl DetailPayload for NoDetail {
    fn stored(answer: Result<Self, String>) -> Result<Option<Value>, Error> {
        match answer {
            Ok(never) => match never {},
            Err(_) => Ok(None),
        }
    }
}

impl<T: WorthBinaryValue + 'static> DetailPayload for T {
    fn stored(answer: Result<Self, String>) -> Result<Option<Value>, Error> {
        let detailed = match answer {
            Ok(value) => Detailed::Computed(value),
            Err(reason) => Detailed::Failed(reason),
        };
        encode_atomic(&detailed).map(Some)
    }
}

/// A restricted field of a settled row. A reader without its right sees it
/// withheld, whether it was computed or not.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Detailed<T> {
    Computed(T),
    Failed(String),
}

/// Reads the payload type out of the field a row declares.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "a restricted field of a settled row is a `Detailed<T>`",
    note = "its failure is stored inside it, under the same policy"
)]
// v2-guard: law-trait
pub trait DetailField {
    type Payload: DetailPayload;
}
impl<T: WorthBinaryValue + 'static> DetailField for Detailed<T> {
    type Payload = T;
}

impl<T: WorthBinaryValue> WorthBinaryValue for Detailed<T> {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("worth.detailed", 1)
        .__derived_field("computed", T::FINGERPRINT)
        .__derived_field("failed", String::FINGERPRINT);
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
            _ => Err(ValueError::NonCanonical {
                reason: "unknown detail payload",
            }),
        }
    }
}

impl<T: __DerivedFieldMarker> __DerivedFieldMarker for Detailed<T> {
    type Storage = crate::Ordinary;
    const CONTENT: crate::__DerivedLayout = T::CONTENT;
}
impl<T: WorthBinaryValue + __DerivedFieldMarker> FieldType for Detailed<T> {
    const SHAPE: FieldShape = FieldShape::atomic();
    const IDENTITY: TypeFingerprint = Self::FINGERPRINT;

    fn to_value(self) -> Result<Value, Error> {
        encode_atomic(&self)
    }
    fn from_value(value: &Value) -> Result<Self, Error> {
        decode_atomic(value)
    }
}
