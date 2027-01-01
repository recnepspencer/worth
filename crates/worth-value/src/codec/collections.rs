//! Column encodings of options, sequences, arrays, sets, maps and tuples.
//!
//! Counts are `u32` little-endian and admitted against the remaining input
//! before any element is read; reservations start at no more than the
//! verified ceiling and grow only with elements actually decoded.

use std::collections::{BTreeMap, BTreeSet};
use std::marker::PhantomData;

use super::{ColumnReader, ColumnWriter, TypeFingerprint, WorthBinaryValue};
use crate::{Error, RawBytes};

/// The most items a fixed-size array may hold: its length is a `u16` tag.
const MAXIMUM_ARRAY_ITEMS: usize = 0xFFFF;

/// The minimum wire width of an `A` followed by a `B`, evaluated at compile
/// time so an overflowing pair of widths refuses to build.
struct PairWireWidth<A, B>(PhantomData<(A, B)>);

impl<A: WorthBinaryValue, B: WorthBinaryValue> PairWireWidth<A, B> {
    const BYTES: usize = match A::MIN_WIRE_BYTES.checked_add(B::MIN_WIRE_BYTES) {
        Some(sum) => sum,
        None => panic!("WorthBinaryValue minimum wire width overflows usize"),
    };
}

/// The `u16` length tag of an array of `len` items: the low 16 bits, which
/// is all of `len` once `MIN_WIRE_BYTES` has admitted the array.
const fn array_length_tag(len: usize) -> u16 {
    let [low, high, ..] = len.to_le_bytes();
    u16::from_le_bytes([low, high])
}

impl<T: WorthBinaryValue> WorthBinaryValue for Option<T> {
    const FINGERPRINT: TypeFingerprint =
        TypeFingerprint::__derived_new("worth.option", 1).__derived_field("some", T::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 1;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.put_bool(self.is_some());
        match self {
            Some(value) => out.write(value),
            None => Ok(()),
        }
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        if input.take_bool()? {
            Ok(Some(input.read()?))
        } else {
            Ok(None)
        }
    }
}

impl<T: WorthBinaryValue> WorthBinaryValue for Vec<T> {
    const FINGERPRINT: TypeFingerprint =
        TypeFingerprint::__derived_new("worth.vec", 1).__derived_field("item", T::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 4;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.put_items(self.len())?;
        self.iter().try_for_each(|item| out.write(item))
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        input.list(|items| items, Vec::push)
    }
}

impl<T: WorthBinaryValue, const N: usize> WorthBinaryValue for [T; N] {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("worth.array", 1)
        .__derived_variant(array_length_tag(N), "len")
        .__derived_field("item", T::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = {
        let Some(width) = T::MIN_WIRE_BYTES.checked_mul(N) else {
            panic!("WorthBinaryValue array width overflows usize");
        };
        assert!(
            width <= RawBytes::MAXIMUM_LENGTH,
            "WorthBinaryValue array exceeds RawBytes::MAXIMUM_LENGTH"
        );
        assert!(
            N <= MAXIMUM_ARRAY_ITEMS,
            "WorthBinaryValue arrays hold at most 65535 items"
        );
        width
    };

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        self.iter().try_for_each(|item| out.write(item))
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        if Self::MIN_WIRE_BYTES > input.remaining() {
            return Err(Error::Truncated {
                needed: Self::MIN_WIRE_BYTES,
                available: input.remaining(),
            });
        }
        let mut items: Vec<T> = ColumnReader::reserve(N)?;
        for _ in 0..N {
            items.push(input.read()?);
        }
        items.try_into().map_err(|_| Error::Truncated {
            needed: N,
            available: 0,
        })
    }
}

impl<T: WorthBinaryValue + Ord> WorthBinaryValue for BTreeSet<T> {
    const FINGERPRINT: TypeFingerprint =
        TypeFingerprint::__derived_new("worth.set", 1).__derived_field("item", T::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 4;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.put_items(self.len())?;
        self.iter().try_for_each(|item| out.write(item))
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        let count = input.take_items(T::MIN_WIRE_BYTES)?;
        let mut items = BTreeSet::new();
        for _ in 0..count {
            let item: T = input.read()?;
            if items.last().is_some_and(|last| *last >= item) {
                return Err(Error::NonCanonical {
                    reason: "set elements are not strictly ascending",
                });
            }
            items.insert(item);
        }
        Ok(items)
    }
}

impl<K: WorthBinaryValue + Ord, V: WorthBinaryValue> WorthBinaryValue for BTreeMap<K, V> {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("worth.map", 1)
        .__derived_field("key", K::FINGERPRINT)
        .__derived_field("value", V::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = {
        // The entry width is checked when the impl is used, not only the parts.
        let _ = PairWireWidth::<K, V>::BYTES;
        4
    };

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.put_items(self.len())?;
        self.iter().try_for_each(|(key, value)| {
            out.write(key)?;
            out.write(value)
        })
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        let count = input.take_items(PairWireWidth::<K, V>::BYTES)?;
        let mut entries = BTreeMap::new();
        for _ in 0..count {
            let key: K = input.read()?;
            if entries
                .last_key_value()
                .is_some_and(|(last, _)| *last >= key)
            {
                return Err(Error::NonCanonical {
                    reason: "map keys are not strictly ascending",
                });
            }
            let value = input.read()?;
            entries.insert(key, value);
        }
        Ok(entries)
    }
}

impl<A: WorthBinaryValue, B: WorthBinaryValue> WorthBinaryValue for (A, B) {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("worth.pair", 1)
        .__derived_field("0", A::FINGERPRINT)
        .__derived_field("1", B::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = PairWireWidth::<A, B>::BYTES;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.write(&self.0)?;
        out.write(&self.1)
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        Ok((input.read()?, input.read()?))
    }
}

macro_rules! tuple {
    ($name:literal, $($i:tt $T:ident),+) => {
        impl<$($T: WorthBinaryValue),+> WorthBinaryValue for ($($T,)+) {
            const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new($name, 1)
                $(.__derived_field(stringify!($i), $T::FINGERPRINT))+;
            const MIN_WIRE_BYTES: usize = 0 $(+ $T::MIN_WIRE_BYTES)+;
            fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
                $(out.write(&self.$i)?;)+
                Ok(())
            }
            fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
                Ok(($(input.read::<$T>()?,)+))
            }
        }
    };
}
tuple!("worth.singleton", 0 A);
tuple!("worth.triple", 0 A, 1 B, 2 C);
tuple!("worth.quad", 0 A, 1 B, 2 C, 3 D);
