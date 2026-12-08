//! Bounded length-prefixed fields and fixed-size arrays.

use super::{
    BinaryColumnField as Field, BinaryColumnReader as Reader, BinaryColumnShape as Shape,
    BinaryValueWriter as Writer, Denial, InlineBytes,
};
use std::collections::{BTreeMap, BTreeSet};
use std::mem::size_of;

fn write_count(count: usize, writer: &mut dyn Writer) -> Result<(), Denial> {
    u32::try_from(count)
        .map_err(|_| Denial::WireBytes)?
        .write_field(writer)
}

fn read_count(input: &mut Reader<'_, '_, '_>, minimum: usize) -> Result<usize, Denial> {
    let count = u32::read_field(input)? as usize;
    if count > input.remaining.len() / minimum {
        return Err(Denial::SequenceLength);
    }
    Ok(count)
}

fn read_bytes<'wire>(input: &mut Reader<'wire, '_, '_>) -> Result<&'wire [u8], Denial> {
    let count = read_count(input, 1)?;
    input.take(count)
}

fn reserve<T>(
    values: &mut Vec<T>,
    additional: usize,
    input: &mut Reader<'_, '_, '_>,
) -> Result<(), Denial> {
    let allocation = additional
        .checked_mul(size_of::<T>())
        .ok_or(Denial::Allocation)?;
    if additional > values.capacity() - values.len() {
        input.admit_allocation(allocation)?;
        values
            .try_reserve_exact(additional)
            .map_err(|_| Denial::Allocation)?;
    }
    Ok(())
}

impl Field for String {
    const SHAPE: Shape = Shape::variable(4);

    fn write_field(&self, writer: &mut dyn Writer) -> Result<(), Denial> {
        write_count(self.len(), writer)?;
        writer.write(self.as_bytes())
    }

    fn read_field(input: &mut Reader<'_, '_, '_>) -> Result<Self, Denial> {
        let bytes = read_bytes(input)?;
        let text = std::str::from_utf8(bytes).map_err(|_| Denial::Malformed)?;
        input.admit_allocation(text.len())?;
        let mut value = String::new();
        value
            .try_reserve_exact(text.len())
            .map_err(|_| Denial::Allocation)?;
        value.push_str(text);
        Ok(value)
    }
}

impl Field for InlineBytes {
    const SHAPE: Shape = Shape::variable(4);

    fn write_field(&self, writer: &mut dyn Writer) -> Result<(), Denial> {
        write_count(self.as_bytes().len(), writer)?;
        writer.write(self.as_bytes())
    }

    fn read_field(input: &mut Reader<'_, '_, '_>) -> Result<Self, Denial> {
        let bytes = read_bytes(input)?;
        Self::admit_length(bytes.len()).map_err(|_| Denial::WireBytes)?;
        let mut value = Vec::new();
        reserve(&mut value, bytes.len(), input)?;
        value.extend_from_slice(bytes);
        Self::try_new(value).map_err(|_| Denial::WireBytes)
    }
}

impl<T: Field> Field for Option<T> {
    const SHAPE: Shape = T::SHAPE.optional();

    fn write_field(&self, writer: &mut dyn Writer) -> Result<(), Denial> {
        self.is_some().write_field(writer)?;
        if let Some(value) = self {
            value.write_field(writer)?;
        }
        Ok(())
    }

    fn read_field(input: &mut Reader<'_, '_, '_>) -> Result<Self, Denial> {
        if bool::read_field(input)? {
            Ok(Some(T::read_field(input)?))
        } else {
            Ok(None)
        }
    }
}

impl<T: Field> Field for Vec<T> {
    const SHAPE: Shape = T::SHAPE.counted();

    fn write_field(&self, writer: &mut dyn Writer) -> Result<(), Denial> {
        write_count(self.len(), writer)?;
        write_items(self, writer)
    }

    fn read_field(input: &mut Reader<'_, '_, '_>) -> Result<Self, Denial> {
        let count = read_count(input, T::SHAPE.minimum)?;
        read_items(count, input)
    }
}

impl<T: Field, const N: usize> Field for [T; N] {
    const SHAPE: Shape = T::SHAPE.repeated(N);

    fn write_field(&self, writer: &mut dyn Writer) -> Result<(), Denial> {
        write_items(self, writer)
    }

    fn read_field(input: &mut Reader<'_, '_, '_>) -> Result<Self, Denial> {
        if Self::SHAPE.minimum > input.remaining.len() {
            return Err(Denial::Malformed);
        }
        input.admission.admit(N, 0)?;
        read_items(N, input)?
            .try_into()
            .map_err(|_| Denial::InternalInconsistency)
    }
}

fn write_items<'a, T: Field>(
    items: impl IntoIterator<Item = &'a T>,
    writer: &mut dyn Writer,
) -> Result<(), Denial> {
    for item in items {
        item.write_field(writer)?;
    }
    Ok(())
}

fn read_items<T: Field>(count: usize, input: &mut Reader<'_, '_, '_>) -> Result<Vec<T>, Denial> {
    let mut values = Vec::new();
    reserve(&mut values, count.min(1024), input)?;
    while values.len() < count {
        let value = T::read_field(input)?;
        if values.len() == values.capacity() {
            let growth = values.len().max(1).min(count - values.len());
            reserve(&mut values, growth, input)?;
        }
        values.push(value);
    }
    Ok(values)
}

impl<T: Field + Ord> Field for BTreeSet<T> {
    const SHAPE: Shape = T::SHAPE.counted();

    fn write_field(&self, writer: &mut dyn Writer) -> Result<(), Denial> {
        write_count(self.len(), writer)?;
        write_items(self, writer)
    }

    fn read_field(input: &mut Reader<'_, '_, '_>) -> Result<Self, Denial> {
        let count = read_count(input, T::SHAPE.minimum)?;
        let mut values = Self::new();
        for _ in 0..count {
            let remaining = input.remaining.len();
            let item = T::read_field(input)?;
            let key_bytes = remaining - input.remaining.len();
            if values.last().is_some_and(|previous| previous >= &item) {
                return Err(Denial::NonCanonicalEncoding);
            }
            admit_tree_entry::<T>(values.len(), key_bytes, input)?;
            values.insert(item);
        }
        Ok(values)
    }
}

impl<K: Field + Ord, V: Field> Field for BTreeMap<K, V> {
    const SHAPE: Shape = {
        let _ = K::SHAPE.counted();
        let _ = V::SHAPE.counted();
        Shape::variable(4)
    };

    fn write_field(&self, writer: &mut dyn Writer) -> Result<(), Denial> {
        write_count(self.len(), writer)?;
        for (key, value) in self {
            key.write_field(writer)?;
            value.write_field(writer)?;
        }
        Ok(())
    }

    fn read_field(input: &mut Reader<'_, '_, '_>) -> Result<Self, Denial> {
        let count = read_count(input, K::SHAPE.then(V::SHAPE).minimum)?;
        let mut values = Self::new();
        for _ in 0..count {
            let remaining = input.remaining.len();
            let key = K::read_field(input)?;
            let key_bytes = remaining - input.remaining.len();
            if values
                .last_key_value()
                .is_some_and(|(previous, _)| previous >= &key)
            {
                return Err(Denial::NonCanonicalEncoding);
            }
            let value = V::read_field(input)?;
            admit_tree_entry::<(K, V)>(values.len(), key_bytes, input)?;
            values.insert(key, value);
        }
        Ok(values)
    }
}

fn admit_tree_entry<T>(
    entries: usize,
    key_bytes: usize,
    input: &mut Reader<'_, '_, '_>,
) -> Result<(), Denial> {
    // Insertion into an ordered tree performs logarithmic comparison work.
    let comparisons = usize::BITS - entries.leading_zeros() + 1;
    input.admission.admit(
        (comparisons as usize).saturating_mul(key_bytes.max(1)),
        size_of::<T>().saturating_add(size_of::<[usize; 8]>()),
    )
}
