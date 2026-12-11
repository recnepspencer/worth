//! Big-endian, order-preserving index keys.
//!
//! `encode_key(a) < encode_key(b)` exactly when `a < b`, so an ordered index
//! compares raw bytes. This grammar shares no writer, reader or byte wrapper
//! with the little-endian column codec, so the two cannot be mixed.
//!
//! A dynamic [`Value`](crate::Value) takes the same grammar through
//! [`Value::ordered_key`](crate::Value::ordered_key), behind its kind's wire
//! tag, for exactly the kinds
//! [`ValueKind::is_ordered`](crate::ValueKind::is_ordered) names: the one
//! contract a declaration admits keys by and every index of the spine
//! encodes them by.

use std::marker::PhantomData;
use std::sync::Arc;

use worth_id::{EntityId, Stamp, TableId};

use crate::{CivilDate, Error, InlineBytes, PersistentNameId, Timestamp};

/// A key type whose byte encoding sorts exactly like its `Ord`.
// v2-guard: law-trait
pub trait OrderedKey: Ord + Sized {
    fn encode_key(&self, out: &mut KeyWriter);

    fn decode_key(input: &mut KeyReader<'_>) -> Result<Self, Error>;
}

/// Accumulates one key's bytes.
#[derive(Debug, Default)]
pub struct KeyWriter {
    bytes: Vec<u8>,
}

impl KeyWriter {
    pub fn write<T: OrderedKey>(&mut self, key: &T) {
        key.encode_key(self);
    }

    fn put(&mut self, bytes: &[u8]) {
        self.bytes.extend_from_slice(bytes);
    }
}

/// Reads one key's bytes.
#[derive(Debug)]
pub struct KeyReader<'a> {
    bytes: &'a [u8],
}

impl<'a> KeyReader<'a> {
    pub fn read<T: OrderedKey>(&mut self) -> Result<T, Error> {
        T::decode_key(self)
    }

    fn take<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        let (head, rest) = self
            .bytes
            .split_first_chunk::<N>()
            .ok_or(Error::Truncated {
                needed: N,
                available: self.bytes.len(),
            })?;
        self.bytes = rest;
        Ok(*head)
    }

    /// Bytes up to the `00 00` terminator, with `00 FF` unescaped to `00`.
    fn take_escaped(&mut self) -> Result<Vec<u8>, Error> {
        let mut out = Vec::new();
        loop {
            let [byte] = self.take::<1>()?;
            if byte != 0 {
                out.push(byte);
                continue;
            }
            match self.take::<1>()? {
                [0x00] => return Ok(out),
                [0xFF] => out.push(0),
                _ => {
                    return Err(Error::NonCanonical {
                        reason: "key escape byte is neither terminator nor escaped zero",
                    });
                }
            }
        }
    }
}

/// Key bytes known to hold a `T`; ordered exactly like `T`.
///
/// Column bytes are never key bytes:
///
/// ```compile_fail
/// let key: worth_value::KeyBytes<u64> = worth_value::encode_column(&5u64).unwrap();
/// ```
///
/// ```compile_fail
/// let column = worth_value::encode_key(&5u64);
/// let _: u64 = worth_value::decode_admitted(&column, worth_value::DecodeBudget::STORED).unwrap();
/// ```
///
/// ```
/// let key = worth_value::encode_key(&5u64);
/// assert_eq!(worth_value::decode_key::<u64>(key.as_bytes()).unwrap(), 5);
/// ```
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct KeyBytes<T> {
    bytes: Vec<u8>,
    ty: PhantomData<fn() -> T>,
}

impl<T: OrderedKey> KeyBytes<T> {
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn decode(&self) -> Result<T, Error> {
        decode_key(&self.bytes)
    }
}

pub fn encode_key<T: OrderedKey>(key: &T) -> KeyBytes<T> {
    let mut out = KeyWriter::default();
    out.write(key);
    KeyBytes {
        bytes: out.bytes,
        ty: PhantomData,
    }
}

/// Decodes exactly one `T`; trailing bytes refuse.
pub fn decode_key<T: OrderedKey>(bytes: &[u8]) -> Result<T, Error> {
    let mut input = KeyReader { bytes };
    let key = input.read()?;
    match input.bytes.len() {
        0 => Ok(key),
        extra => Err(Error::TrailingBytes { extra }),
    }
}

macro_rules! unsigned_key {
    ($($ty:ty),*) => {$(
        impl OrderedKey for $ty {
            fn encode_key(&self, out: &mut KeyWriter) {
                out.put(&self.to_be_bytes());
            }

            fn decode_key(input: &mut KeyReader<'_>) -> Result<Self, Error> {
                Ok(<$ty>::from_be_bytes(input.take()?))
            }
        }
    )*};
}

macro_rules! signed_key {
    ($($ty:ty => $unsigned:ty),*) => {$(
        impl OrderedKey for $ty {
            fn encode_key(&self, out: &mut KeyWriter) {
                // Flipping the sign bit maps two's complement onto unsigned order.
                let flipped = self.cast_unsigned() ^ (1 << (<$unsigned>::BITS - 1));
                out.put(&flipped.to_be_bytes());
            }

            fn decode_key(input: &mut KeyReader<'_>) -> Result<Self, Error> {
                let flipped = <$unsigned>::from_be_bytes(input.take()?);
                Ok((flipped ^ (1 << (<$unsigned>::BITS - 1))).cast_signed())
            }
        }
    )*};
}

unsigned_key!(u8, u16, u32, u64, u128);
signed_key!(i8 => u8, i16 => u16, i32 => u32, i64 => u64, i128 => u128);

impl OrderedKey for bool {
    fn encode_key(&self, out: &mut KeyWriter) {
        out.put(&[u8::from(*self)]);
    }

    fn decode_key(input: &mut KeyReader<'_>) -> Result<Self, Error> {
        match input.take::<1>()? {
            [0] => Ok(false),
            [1] => Ok(true),
            [byte] => Err(Error::InvalidBool { byte }),
        }
    }
}

fn put_escaped(out: &mut KeyWriter, bytes: &[u8]) {
    for &byte in bytes {
        if byte == 0 {
            out.put(&[0x00, 0xFF]);
        } else {
            out.put(&[byte]);
        }
    }
    out.put(&[0x00, 0x00]);
}

impl OrderedKey for String {
    fn encode_key(&self, out: &mut KeyWriter) {
        put_escaped(out, self.as_bytes());
    }

    fn decode_key(input: &mut KeyReader<'_>) -> Result<Self, Error> {
        String::from_utf8(input.take_escaped()?).map_err(|_| Error::InvalidUtf8)
    }
}

/// Shared text orders and encodes exactly as owned text.
impl OrderedKey for Arc<str> {
    fn encode_key(&self, out: &mut KeyWriter) {
        put_escaped(out, self.as_bytes());
    }

    fn decode_key(input: &mut KeyReader<'_>) -> Result<Self, Error> {
        String::decode_key(input).map(Arc::from)
    }
}

impl OrderedKey for InlineBytes {
    fn encode_key(&self, out: &mut KeyWriter) {
        put_escaped(out, self.as_bytes());
    }

    fn decode_key(input: &mut KeyReader<'_>) -> Result<Self, Error> {
        InlineBytes::try_new(input.take_escaped()?)
    }
}

impl OrderedKey for EntityId {
    fn encode_key(&self, out: &mut KeyWriter) {
        out.write(&self.table().get());
        out.write(&self.slot());
        out.write(&self.generation());
    }

    fn decode_key(input: &mut KeyReader<'_>) -> Result<Self, Error> {
        let table = TableId::new(input.read()?);
        Ok(EntityId::new(table, input.read()?, input.read()?))
    }
}

impl OrderedKey for Stamp {
    fn encode_key(&self, out: &mut KeyWriter) {
        out.write(&self.epoch().get());
        out.write(&self.seq().get());
    }

    fn decode_key(input: &mut KeyReader<'_>) -> Result<Self, Error> {
        let epoch = worth_id::RecoveryEpoch::new(input.read()?);
        Ok(Stamp::new(epoch, worth_id::CommitSeq::new(input.read()?)))
    }
}

impl OrderedKey for CivilDate {
    fn encode_key(&self, out: &mut KeyWriter) {
        out.write(&self.days_since_unix_epoch());
    }

    fn decode_key(input: &mut KeyReader<'_>) -> Result<Self, Error> {
        Ok(Self::from_days_since_unix_epoch(input.read()?))
    }
}

impl OrderedKey for Timestamp {
    fn encode_key(&self, out: &mut KeyWriter) {
        out.write(&self.unix_micros());
    }

    fn decode_key(input: &mut KeyReader<'_>) -> Result<Self, Error> {
        Ok(Self::from_unix_micros(input.read()?))
    }
}

impl OrderedKey for PersistentNameId {
    fn encode_key(&self, out: &mut KeyWriter) {
        out.put(&self.to_bytes());
    }

    fn decode_key(input: &mut KeyReader<'_>) -> Result<Self, Error> {
        Ok(Self::from_bytes(input.take()?))
    }
}

impl<A: OrderedKey, B: OrderedKey> OrderedKey for (A, B) {
    fn encode_key(&self, out: &mut KeyWriter) {
        out.write(&self.0);
        out.write(&self.1);
    }

    fn decode_key(input: &mut KeyReader<'_>) -> Result<Self, Error> {
        Ok((input.read()?, input.read()?))
    }
}

impl<A: OrderedKey, B: OrderedKey, C: OrderedKey> OrderedKey for (A, B, C) {
    fn encode_key(&self, out: &mut KeyWriter) {
        out.write(&self.0);
        out.write(&self.1);
        out.write(&self.2);
    }

    fn decode_key(input: &mut KeyReader<'_>) -> Result<Self, Error> {
        Ok((input.read()?, input.read()?, input.read()?))
    }
}
