//! Canonical little-endian column fields. Ordered keys have their own grammar.

use super::{
    BinaryValueDelegate, BinaryValueWriter, ValueCodecDenial as Denial, ValueDecodeAdmission,
    WorthBinaryWireField,
};
use std::marker::PhantomData;
use worth_foundational::facade::InlineBytes;

mod collections;
mod shape;

pub use shape::BinaryColumnShape;

#[diagnostic::on_unimplemented(
    message = "`{Self}` has no canonical binary column encoding",
    note = "use CanonicalF32 or CanonicalF64 for floats, InlineBytes for raw bytes, or derive WorthBinaryValue for structured values"
)]
pub trait BinaryColumnField: Sized + 'static {
    const SHAPE: BinaryColumnShape;

    fn write_field(&self, writer: &mut dyn BinaryValueWriter) -> Result<(), Denial>;

    fn read_field(input: &mut BinaryColumnReader<'_, '_, '_>) -> Result<Self, Denial>;
}

pub trait DerivedBinaryColumn: BinaryColumnField {
    const MAXIMUM_WIRE_BYTES: usize;

    fn write_payload(&self, writer: &mut dyn BinaryValueWriter) -> Result<(), Denial>;

    fn read_payload(input: &mut BinaryColumnReader<'_, '_, '_>) -> Result<Self, Denial>;
}

pub struct DerivedBinaryDelegate<T>(PhantomData<fn() -> T>);

impl<T: DerivedBinaryColumn> BinaryValueDelegate for DerivedBinaryDelegate<T> {
    type Value = T;
    const MINIMUM_WIRE_BYTES: usize = T::SHAPE.minimum;
    const MAXIMUM_WIRE_BYTES: usize = T::MAXIMUM_WIRE_BYTES;

    fn encode(value: &T, writer: &mut dyn BinaryValueWriter) -> Result<(), Denial> {
        value.write_payload(writer)
    }

    fn admit(raw: &[u8], admission: &mut ValueDecodeAdmission<'_>) -> Result<T, Denial> {
        if raw.len() > T::MAXIMUM_WIRE_BYTES {
            return Err(Denial::WireBytes);
        }
        let mut input = BinaryColumnReader {
            remaining: raw,
            admission,
        };
        let value = T::read_payload(&mut input)?;
        if !input.remaining.is_empty() {
            return Err(Denial::TrailingBytes);
        }
        Ok(value)
    }
}

pub struct BinaryColumnReader<'wire, 'borrow, 'request> {
    remaining: &'wire [u8],
    admission: &'borrow mut ValueDecodeAdmission<'request>,
}

impl<'wire> BinaryColumnReader<'wire, '_, '_> {
    pub(crate) fn take(&mut self, len: usize) -> Result<&'wire [u8], Denial> {
        let (bytes, remaining) = self
            .remaining
            .split_at_checked(len)
            .ok_or(Denial::Malformed)?;
        self.admission.admit(len.saturating_add(1), 0)?;
        self.remaining = remaining;
        Ok(bytes)
    }

    pub(crate) fn admit_allocation(&mut self, bytes: usize) -> Result<(), Denial> {
        self.admission.admit(1, bytes)
    }

    pub fn within<T>(
        &mut self,
        maximum: usize,
        read: impl FnOnce(&mut Self) -> Result<T, Denial>,
    ) -> Result<T, Denial> {
        let width = self.remaining.len().min(maximum);
        let (bounded, suffix) = self.remaining.split_at(width);
        let original = self.remaining;
        self.remaining = bounded;
        let value = read(self);
        let consumed = width - self.remaining.len();
        self.remaining = &original[consumed..];
        match value {
            Err(Denial::Malformed) if !suffix.is_empty() => Err(Denial::WireBytes),
            value => value,
        }
    }
}

pub struct BinaryColumnWriter<'a> {
    destination: &'a mut dyn BinaryValueWriter,
    remaining: usize,
}

impl<'a> BinaryColumnWriter<'a> {
    pub fn new(destination: &'a mut dyn BinaryValueWriter, remaining: usize) -> Self {
        Self {
            destination,
            remaining,
        }
    }
}

impl BinaryValueWriter for BinaryColumnWriter<'_> {
    fn write(&mut self, bytes: &[u8]) -> Result<(), Denial> {
        self.remaining = self
            .remaining
            .checked_sub(bytes.len())
            .ok_or(Denial::WireBytes)?;
        self.destination.write(bytes)
    }
}

impl<T: WorthBinaryWireField> BinaryColumnField for T {
    const SHAPE: BinaryColumnShape = BinaryColumnShape::fixed(T::WIRE_BYTES);

    fn write_field(&self, writer: &mut dyn BinaryValueWriter) -> Result<(), Denial> {
        self.encode_binary_field(writer)
    }

    fn read_field(input: &mut BinaryColumnReader<'_, '_, '_>) -> Result<Self, Denial> {
        let bytes = input.take(T::WIRE_BYTES)?;
        T::decode_binary_field(bytes, input.admission)
    }
}

impl BinaryColumnField for () {
    const SHAPE: BinaryColumnShape = BinaryColumnShape::EMPTY;

    fn write_field(&self, _: &mut dyn BinaryValueWriter) -> Result<(), Denial> {
        Ok(())
    }

    fn read_field(_: &mut BinaryColumnReader<'_, '_, '_>) -> Result<Self, Denial> {
        Ok(())
    }
}
