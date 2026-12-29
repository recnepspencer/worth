//! Column encodings of fixed-width and text scalars.

use std::sync::Arc;

use worth_id::{EntityId, Stamp};

use super::{ColumnReader, ColumnWriter, TypeFingerprint, WorthBinaryValue};
use crate::{
    BigInt, BlobRef, CanonicalF32, CanonicalF64, CivilDate, Decimal, Error, InlineBytes,
    PersistentNameId, Timestamp,
};

macro_rules! fixed_int {
    ($($ty:ty => $name:literal),* $(,)?) => {$(
        impl WorthBinaryValue for $ty {
    const REFERENCES: crate::References = crate::References::None;
            const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new($name, 1);
            const MIN_WIRE_BYTES: usize = size_of::<$ty>();

            fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
                out.put(&self.to_le_bytes());
                Ok(())
            }

            fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
                Ok(<$ty>::from_le_bytes(input.take_array()?))
            }
        }
    )*};
}

fixed_int!(
    u8 => "worth.u8", u16 => "worth.u16", u64 => "worth.u64", u128 => "worth.u128",
    i8 => "worth.i8", i16 => "worth.i16", i32 => "worth.i32", i64 => "worth.i64", i128 => "worth.i128",
);

impl WorthBinaryValue for u32 {
    const REFERENCES: crate::References = crate::References::None;
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("worth.u32", 1);
    const MIN_WIRE_BYTES: usize = 4;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.put_u32(*self);
        Ok(())
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        input.take_u32()
    }
}

impl WorthBinaryValue for bool {
    const REFERENCES: crate::References = crate::References::None;
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("worth.bool", 1);
    const MIN_WIRE_BYTES: usize = 1;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.put_bool(*self);
        Ok(())
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        input.take_bool()
    }
}

impl WorthBinaryValue for CanonicalF32 {
    const REFERENCES: crate::References = crate::References::None;
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("worth.f32", 1);
    const MIN_WIRE_BYTES: usize = 4;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.put(&self.bits().to_le_bytes());
        Ok(())
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        let bits = u32::from_le_bytes(input.take_array()?);
        if !Self::is_canonical_bits(bits) {
            return Err(Error::NonCanonical {
                reason: "NaN with a non-canonical payload",
            });
        }
        Ok(Self::from_bits(bits))
    }
}

impl WorthBinaryValue for CanonicalF64 {
    const REFERENCES: crate::References = crate::References::None;
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("worth.f64", 1);
    const MIN_WIRE_BYTES: usize = 8;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.put(&self.bits().to_le_bytes());
        Ok(())
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        let bits = u64::from_le_bytes(input.take_array()?);
        match Self::from_bits(bits) {
            Ok(value) if value.bits() == bits => Ok(value),
            _ => Err(Error::NonCanonical {
                reason: "expected finite binary64 without negative zero",
            }),
        }
    }
}

impl WorthBinaryValue for Decimal {
    const REFERENCES: crate::References = crate::References::None;
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("worth.decimal", 1);
    const MIN_WIRE_BYTES: usize = 17;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.put(&self.coefficient().to_le_bytes());
        out.write_tag_u8(self.scale());
        Ok(())
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        let coefficient = i128::from_le_bytes(input.take_array()?);
        let scale = input.read_tag_u8()?;
        Decimal::from_canonical_parts(coefficient, scale)
    }
}

impl WorthBinaryValue for BigInt {
    const REFERENCES: crate::References = crate::References::None;
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("worth.bigint", 1);
    const MIN_WIRE_BYTES: usize = 5;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.put_bool(self.is_negative());
        out.put_count(self.limbs().len())?;
        self.limbs().iter().for_each(|limb| out.put_u32(*limb));
        Ok(())
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        let negative = input.take_bool()?;
        let count = input.take_count(4)?;
        let mut limbs = ColumnReader::reserve(count)?;
        for _ in 0..count {
            limbs.push(input.take_u32()?);
        }
        BigInt::from_limbs(negative, limbs)
    }
}

impl WorthBinaryValue for CivilDate {
    const REFERENCES: crate::References = crate::References::None;
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("worth.date", 1);
    const MIN_WIRE_BYTES: usize = 4;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.put(&self.days_since_unix_epoch().to_le_bytes());
        Ok(())
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        Ok(Self::from_days_since_unix_epoch(i32::from_le_bytes(
            input.take_array()?,
        )))
    }
}

impl WorthBinaryValue for Timestamp {
    const REFERENCES: crate::References = crate::References::None;
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("worth.timestamp", 1);
    const MIN_WIRE_BYTES: usize = 8;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.put(&self.unix_micros().to_le_bytes());
        Ok(())
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        Ok(Self::from_unix_micros(i64::from_le_bytes(
            input.take_array()?,
        )))
    }
}

impl WorthBinaryValue for EntityId {
    const REFERENCES: crate::References = crate::References::Present;
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("worth.entity", 1);
    const MIN_WIRE_BYTES: usize = EntityId::WIRE_BYTES;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.put(&self.to_le_bytes());
        Ok(())
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        Ok(EntityId::from_le_bytes(input.take_array()?))
    }
}

impl WorthBinaryValue for Stamp {
    const REFERENCES: crate::References = crate::References::None;
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("worth.stamp", 1);
    const MIN_WIRE_BYTES: usize = 12;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.put_u32(self.epoch().get());
        out.put(&self.seq().get().to_le_bytes());
        Ok(())
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        let epoch = worth_id::RecoveryEpoch::new(input.take_u32()?);
        let seq = worth_id::CommitSeq::new(u64::from_le_bytes(input.take_array()?));
        Ok(Stamp::new(epoch, seq))
    }
}

impl WorthBinaryValue for PersistentNameId {
    const REFERENCES: crate::References = crate::References::Present;
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("worth.persistent_name", 1);
    const MIN_WIRE_BYTES: usize = PersistentNameId::WIRE_BYTES;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.put(&self.to_bytes());
        Ok(())
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        Ok(Self::from_bytes(input.take_array()?))
    }
}

impl WorthBinaryValue for BlobRef {
    const REFERENCES: crate::References = crate::References::None;
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("worth.blob_ref", 1);
    const MIN_WIRE_BYTES: usize = BlobRef::WIRE_BYTES;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.put(&self.to_bytes());
        Ok(())
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        BlobRef::from_bytes(&input.take_array()?)
    }
}

impl WorthBinaryValue for String {
    const REFERENCES: crate::References = crate::References::None;
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("worth.text", 1);
    const MIN_WIRE_BYTES: usize = 4;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        put_text(out, self)
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        take_text(input).map(str::to_owned)
    }
}

/// Shared text has the same wire form and fingerprint as owned text.
impl WorthBinaryValue for Arc<str> {
    const REFERENCES: crate::References = crate::References::None;
    const FINGERPRINT: TypeFingerprint = String::FINGERPRINT;
    const MIN_WIRE_BYTES: usize = String::MIN_WIRE_BYTES;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        put_text(out, self)
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        take_text(input).map(Arc::from)
    }
}

fn put_text(out: &mut ColumnWriter, text: &str) -> Result<(), Error> {
    out.put_count(text.len())?;
    out.put(text.as_bytes());
    Ok(())
}

fn take_text<'a>(input: &mut ColumnReader<'a>) -> Result<&'a str, Error> {
    let length = input.take_length()?;
    std::str::from_utf8(input.take(length)?).map_err(|_| Error::InvalidUtf8)
}

impl WorthBinaryValue for InlineBytes {
    const REFERENCES: crate::References = crate::References::None;
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("worth.bytes", 1);
    const MIN_WIRE_BYTES: usize = 4;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.put_count(self.len())?;
        out.put(self.as_bytes());
        Ok(())
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        let length = input.take_length()?;
        InlineBytes::try_new(input.take(length)?)
    }
}
