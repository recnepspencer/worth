//! Typed references to content stored in the blob store.

use std::fmt;
use std::marker::PhantomData;

use worth_value::{
    BlobRef, ColumnReader, ColumnWriter, TypeFingerprint, Value, ValueKind, WorthBinaryValue,
};

use super::{__DerivedFieldMarker, kind_mismatch, FieldShape, FieldType};
use crate::Error;

/// A blob-backed field whose content decodes as `T`: large or derived
/// payloads (images, waveforms, documents) live in the blob store and the row
/// holds only this reference. A `BlobField<A>` is never a `BlobField<B>`.
pub struct BlobField<T> {
    blob: BlobRef,
    content: PhantomData<fn() -> T>,
}

impl<T> BlobField<T> {
    const fn new(blob: BlobRef) -> Self {
        Self {
            blob,
            content: PhantomData,
        }
    }

    pub const fn blob(&self) -> &BlobRef {
        &self.blob
    }
}

impl<T> Clone for BlobField<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for BlobField<T> {}

impl<T> PartialEq for BlobField<T> {
    fn eq(&self, other: &Self) -> bool {
        self.blob == other.blob
    }
}

impl<T> Eq for BlobField<T> {}

impl<T> fmt::Debug for BlobField<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("BlobField").field(&self.blob).finish()
    }
}

impl<T: WorthBinaryValue> WorthBinaryValue for BlobField<T> {
    const REFERENCES: crate::References = T::REFERENCES;
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("worth.blob_field", 1)
        .__derived_field("blob", BlobRef::FINGERPRINT)
        .__derived_field("content", T::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = BlobRef::MIN_WIRE_BYTES;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), worth_value::Error> {
        out.write(&self.blob)
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, worth_value::Error> {
        input.read().map(Self::new)
    }
}

impl<T> __DerivedFieldMarker for BlobField<T> {}
impl<T: FieldType + WorthBinaryValue> FieldType for BlobField<T> {
    const REFERENCE_CONTENT: crate::References = Self::REFERENCES;
    const SHAPE: FieldShape = FieldShape::stored(ValueKind::Blob);
    const IDENTITY: TypeFingerprint = Self::FINGERPRINT;

    fn to_value(self) -> Result<Value, Error> {
        Ok(Value::blob(self.blob))
    }

    fn from_value(value: &Value) -> Result<Self, Error> {
        let Value::Blob(blob) = value else {
            return Err(kind_mismatch(ValueKind::Blob, value));
        };
        Ok(Self::new(**blob))
    }
}

mod sealed {
    // v2-guard: law-trait
    pub trait Slot {}
}

/// A declared blob field, required or optional.
// v2-guard: law-trait
pub trait BlobSlot: FieldType + sealed::Slot {}

impl<T> sealed::Slot for BlobField<T> {}
impl<T> sealed::Slot for Option<BlobField<T>> {}
impl<T: FieldType + WorthBinaryValue> BlobSlot for BlobField<T> {}
impl<T: FieldType + WorthBinaryValue> BlobSlot for Option<BlobField<T>> {}
