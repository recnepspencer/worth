use super::references::{ContentRefId, EntityId};
use super::scalar_kind::ScalarAspectType;
use super::scalar_wrappers::{
    CanonicalBigInt, CanonicalDate, CanonicalDecimal, CanonicalF32, CanonicalF64,
    CanonicalRational, CanonicalTime, CanonicalTimestamp, CanonicalTimestampTz, InternedString,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum AspectValue {
    Null,
    Bool(bool),
    Int8(i8),
    Int16(i16),
    Int32(i32),
    Int64(i64),
    UInt8(u8),
    UInt16(u16),
    UInt32(u32),
    UInt64(u64),
    Float32(CanonicalF32),
    Float64(CanonicalF64),
    Decimal(CanonicalDecimal),
    BigInt(CanonicalBigInt),
    Rational(CanonicalRational),
    String(InternedString),
    Uuid([u8; 16]),
    Date(CanonicalDate),
    Time(CanonicalTime),
    Timestamp(CanonicalTimestamp),
    TimestampTz(CanonicalTimestampTz),
    EntityRef(EntityId),
    ContentRef(ContentRefId),
    InlineBytes(super::scalar_wrappers::InlineBytes),
}

impl AspectValue {
    /// Reachable storage retained by a cloned value's independent holder.
    /// Stored text shares its proof cell; that lifetime remains funded even
    /// though the physical clone invoice excludes the existing proof backing.
    pub fn clone_retained_storage_bytes(&self) -> Option<usize> {
        match self {
            Self::String(InternedString::Stored(value)) => {
                crate::facade::StoredValueText::fresh_decode_allocation_bytes(value.as_str().len())
            }
            Self::Null
            | Self::Bool(_)
            | Self::Int8(_)
            | Self::Int16(_)
            | Self::Int32(_)
            | Self::Int64(_)
            | Self::UInt8(_)
            | Self::UInt16(_)
            | Self::UInt32(_)
            | Self::UInt64(_)
            | Self::Float32(_)
            | Self::Float64(_)
            | Self::Decimal(_)
            | Self::BigInt(_)
            | Self::Rational(_)
            | Self::String(InternedString::Raw(_))
            | Self::String(InternedString::Symbol(_))
            | Self::Uuid(_)
            | Self::Date(_)
            | Self::Time(_)
            | Self::Timestamp(_)
            | Self::TimestampTz(_)
            | Self::EntityRef(_)
            | Self::ContentRef(_)
            | Self::InlineBytes(_) => self.clone_allocation_bytes(),
        }
    }

    /// Checked heap allocated by this value's derived Clone, excluding inline storage.
    /// String clones retain their length, not the source's spare capacity.
    pub fn clone_allocation_bytes(&self) -> Option<usize> {
        Some(match self {
            Self::Decimal(value) => value.as_str().len(),
            Self::BigInt(value) => value.as_str().len(),
            Self::Rational(value) => value
                .numerator
                .as_str()
                .len()
                .checked_add(value.denominator.as_str().len())?,
            Self::String(InternedString::Raw(value)) => value.len(),
            Self::String(InternedString::Stored(value)) => value.clone_allocation_bytes()?,
            Self::InlineBytes(value) => value.as_bytes().len(),
            Self::Null
            | Self::Bool(_)
            | Self::Int8(_)
            | Self::Int16(_)
            | Self::Int32(_)
            | Self::Int64(_)
            | Self::UInt8(_)
            | Self::UInt16(_)
            | Self::UInt32(_)
            | Self::UInt64(_)
            | Self::Float32(_)
            | Self::Float64(_)
            | Self::String(InternedString::Symbol(_))
            | Self::Uuid(_)
            | Self::Date(_)
            | Self::Time(_)
            | Self::Timestamp(_)
            | Self::TimestampTz(_)
            | Self::EntityRef(_)
            | Self::ContentRef(_) => 0,
        })
    }

    pub fn into_raw_text(self) -> Option<String> {
        match self {
            Self::String(text) => text.into_raw_text(),
            _ => None,
        }
    }

    /// Borrow resolved text independently of its immutable storage backing.
    pub fn raw_text(&self) -> Option<&str> {
        match self {
            Self::String(text) => text.raw_text(),
            _ => None,
        }
    }

    pub fn value_family(&self) -> ScalarAspectType {
        match self {
            Self::Null => ScalarAspectType::Null,
            Self::Bool(_) => ScalarAspectType::Bool,
            Self::Int8(_) => ScalarAspectType::Int8,
            Self::Int16(_) => ScalarAspectType::Int16,
            Self::Int32(_) => ScalarAspectType::Int32,
            Self::Int64(_) => ScalarAspectType::Int64,
            Self::UInt8(_) => ScalarAspectType::UInt8,
            Self::UInt16(_) => ScalarAspectType::UInt16,
            Self::UInt32(_) => ScalarAspectType::UInt32,
            Self::UInt64(_) => ScalarAspectType::UInt64,
            Self::Float32(_) => ScalarAspectType::Float32,
            Self::Float64(_) => ScalarAspectType::Float64,
            Self::Decimal(_) => ScalarAspectType::Decimal,
            Self::BigInt(_) => ScalarAspectType::BigInt,
            Self::Rational(_) => ScalarAspectType::Rational,
            Self::String(_) => ScalarAspectType::String,
            Self::Uuid(_) => ScalarAspectType::Uuid,
            Self::Date(_) => ScalarAspectType::Date,
            Self::Time(_) => ScalarAspectType::Time,
            Self::Timestamp(_) => ScalarAspectType::Timestamp,
            Self::TimestampTz(_) => ScalarAspectType::TimestampTz,
            Self::EntityRef(_) => ScalarAspectType::EntityRef,
            Self::ContentRef(_) => ScalarAspectType::ContentRef,
            Self::InlineBytes(_) => ScalarAspectType::InlineBytes,
        }
    }

    /// Checks the borrowed scalar representation without allocating or normalizing it.
    pub fn has_canonical_representation(&self) -> bool {
        match self {
            Self::Float32(value) => value.is_canonical(),
            Self::Float64(value) => value.is_canonical(),
            Self::Decimal(value) => value.is_canonical(),
            Self::BigInt(value) => value.is_canonical(),
            Self::Rational(value) => value.is_canonical(),
            Self::Time(value) => value.is_canonical(),
            Self::TimestampTz(value) => value.is_canonical(),
            _ => true,
        }
    }

    /// Stable logical width of the native value, excluding allocator layout.
    pub fn semantic_byte_width(&self) -> usize {
        match self {
            Self::Null => 1,
            Self::Bool(_) | Self::Int8(_) | Self::UInt8(_) => 2,
            Self::Int16(_) | Self::UInt16(_) => 3,
            Self::Int32(_) | Self::UInt32(_) | Self::Float32(_) | Self::Date(_) => 5,
            Self::Int64(_)
            | Self::UInt64(_)
            | Self::Float64(_)
            | Self::Time(_)
            | Self::Timestamp(_) => 9,
            Self::ContentRef(_) => 33,
            Self::Decimal(value) => 1_usize.saturating_add(value.as_str().len()),
            Self::BigInt(value) => 1_usize.saturating_add(value.as_str().len()),
            Self::Rational(value) => 1_usize
                .saturating_add(value.numerator.as_str().len())
                .saturating_add(value.denominator.as_str().len()),
            Self::String(super::scalar_wrappers::InternedString::Raw(value)) => {
                1_usize.saturating_add(value.len())
            }
            Self::String(super::scalar_wrappers::InternedString::Stored(value)) => {
                1_usize.saturating_add(value.as_str().len())
            }
            Self::String(super::scalar_wrappers::InternedString::Symbol(_)) => 5,
            Self::Uuid(_) => 17,
            Self::TimestampTz(_) => 13,
            Self::EntityRef(_) => 17,
            Self::InlineBytes(value) => 1 + value.as_bytes().len(),
        }
    }

    /// Reachable backing retained by this value, excluding its inline handle.
    pub fn owned_retained_bytes(&self) -> usize {
        use crate::allocation_layout::live_vec_bytes;
        match self {
            Self::Decimal(value) => live_vec_bytes::<u8>(value.0.capacity()),
            Self::BigInt(value) => live_vec_bytes::<u8>(value.0.capacity()),
            Self::Rational(value) => live_vec_bytes::<u8>(value.numerator.0.capacity())
                .saturating_add(live_vec_bytes::<u8>(value.denominator.0.capacity())),
            Self::String(value) => value.owned_retained_bytes(),
            Self::InlineBytes(value) => value.owned_retained_bytes(),
            _ => 0,
        }
    }

    pub(crate) fn visit_allocations(
        &self,
        ancestor_unique: bool,
        owner_birth_seq: Option<u64>,
        visitor: &mut dyn crate::aspects::FoundationalAllocationVisitor,
    ) {
        use crate::aspects::allocation_visitor::{visit_bytes_buffer, visit_string_buffer};
        match self {
            Self::Decimal(value) => {
                visit_string_buffer(&value.0, ancestor_unique, owner_birth_seq, visitor)
            }
            Self::BigInt(value) => {
                visit_string_buffer(&value.0, ancestor_unique, owner_birth_seq, visitor)
            }
            Self::Rational(value) => {
                visit_string_buffer(
                    &value.numerator.0,
                    ancestor_unique,
                    owner_birth_seq,
                    visitor,
                );
                visit_string_buffer(
                    &value.denominator.0,
                    ancestor_unique,
                    owner_birth_seq,
                    visitor,
                );
            }
            Self::String(value) => {
                value.visit_allocations(ancestor_unique, owner_birth_seq, visitor)
            }
            Self::InlineBytes(value) => visit_bytes_buffer(
                value.as_bytes(),
                value.owned_retained_bytes(),
                ancestor_unique,
                owner_birth_seq,
                visitor,
            ),
            _ => {}
        }
    }

    pub(crate) fn visit_new_allocations(
        &self,
        previous: Option<&Self>,
        ancestor_unique: bool,
        owner_birth_seq: Option<u64>,
        visitor: &mut dyn crate::aspects::FoundationalAllocationVisitor,
    ) {
        match (self, previous) {
            (Self::String(current), Some(Self::String(prior))) => {
                current.visit_new_allocations(
                    Some(prior),
                    ancestor_unique,
                    owner_birth_seq,
                    visitor,
                );
            }
            _ => self.visit_allocations(ancestor_unique, owner_birth_seq, visitor),
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod retained_backing;
