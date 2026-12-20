//! The one value representation stored in rows.

use std::sync::Arc;

use worth_id::{EntityId, Stamp};

use crate::codec::{
    encode_key, ColumnReader, ColumnWriter, OrderedKey, TypeFingerprint, WorthBinaryValue,
};
use crate::{
    BigInt, BlobRef, CanonicalF64, CivilDate, Decimal, Error, InlineBytes, PersistentNameId,
    SecretEnvelope, Timestamp,
};

/// One stored value. Each semantic kind is its own variant: identities,
/// names, blob references, sealed secrets, exact numbers and stamps are never
/// carried as text or raw bytes.
///
/// A value is at most 24 bytes. Every payload wider than 16 bytes, and every
/// heap payload, is shared behind an [`Arc`], so cloning a value never copies
/// or allocates.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Value {
    Bool(bool),
    Int(i64),
    UInt(u64),
    Float(CanonicalF64),
    Decimal(Arc<Decimal>),
    BigInt(Arc<BigInt>),
    Text(Arc<str>),
    Bytes(InlineBytes),
    Date(CivilDate),
    Timestamp(Timestamp),
    Entity(EntityId),
    Name(Arc<PersistentNameId>),
    Blob(Arc<BlobRef>),
    Secret(Arc<SecretEnvelope>),
    Stamp(Stamp),
}

const _: () = assert!(std::mem::size_of::<Value>() <= 24);

/// The kind of a [`Value`], as a schema declares it. The discriminant is the
/// value's canonical wire tag.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[repr(u8)]
pub enum ValueKind {
    Bool = 0,
    Int = 1,
    UInt = 2,
    Float = 3,
    Decimal = 4,
    BigInt = 5,
    Text = 6,
    Bytes = 7,
    Date = 8,
    Timestamp = 9,
    Entity = 10,
    Name = 11,
    Blob = 12,
    Secret = 13,
    Stamp = 14,
}

impl ValueKind {
    const ALL: [Self; 15] = [
        Self::Bool,
        Self::Int,
        Self::UInt,
        Self::Float,
        Self::Decimal,
        Self::BigInt,
        Self::Text,
        Self::Bytes,
        Self::Date,
        Self::Timestamp,
        Self::Entity,
        Self::Name,
        Self::Blob,
        Self::Secret,
        Self::Stamp,
    ];

    /// The canonical wire tag: this kind's discriminant, stable across
    /// releases (a stored value's encoding and a field aspect's identity
    /// both name it).
    pub const fn wire_tag(self) -> u8 {
        match self {
            Self::Bool => 0,
            Self::Int => 1,
            Self::UInt => 2,
            Self::Float => 3,
            Self::Decimal => 4,
            Self::BigInt => 5,
            Self::Text => 6,
            Self::Bytes => 7,
            Self::Date => 8,
            Self::Timestamp => 9,
            Self::Entity => 10,
            Self::Name => 11,
            Self::Blob => 12,
            Self::Secret => 13,
            Self::Stamp => 14,
        }
    }

    fn from_tag(tag: u8) -> Result<Self, Error> {
        Self::ALL
            .get(usize::from(tag))
            .copied()
            .ok_or(Error::UnknownTag {
                tag: u16::from(tag),
            })
    }
}

impl Value {
    /// An equal value whose allocations are independent of the source.
    /// Use at boundaries where sharing itself would be observable.
    pub fn detached(&self) -> Self {
        match self {
            Self::Bool(_)
            | Self::Int(_)
            | Self::UInt(_)
            | Self::Float(_)
            | Self::Date(_)
            | Self::Timestamp(_)
            | Self::Entity(_)
            | Self::Stamp(_) => self.clone(),
            Self::Decimal(value) => Self::decimal(**value),
            Self::BigInt(value) => Self::big_int((**value).clone()),
            Self::Text(value) => Self::text(value.as_ref()),
            Self::Bytes(value) => Self::Bytes(value.detached()),
            Self::Name(value) => Self::name(**value),
            Self::Blob(value) => Self::blob(**value),
            Self::Secret(value) => Self::secret(value.detached()),
        }
    }

    /// Text shared with `text`'s allocation when it is already an
    /// `Arc<str>`; the other builders below place their payload in a new
    /// shared allocation.
    pub fn text(text: impl Into<Arc<str>>) -> Self {
        Self::Text(text.into())
    }

    pub fn decimal(decimal: Decimal) -> Self {
        Self::Decimal(Arc::new(decimal))
    }

    pub fn big_int(integer: BigInt) -> Self {
        Self::BigInt(Arc::new(integer))
    }

    pub fn name(name: PersistentNameId) -> Self {
        Self::Name(Arc::new(name))
    }

    pub fn blob(blob: BlobRef) -> Self {
        Self::Blob(Arc::new(blob))
    }

    pub fn secret(envelope: SecretEnvelope) -> Self {
        Self::Secret(Arc::new(envelope))
    }

    /// The blob this value keeps alive. Every walk that retains, copies or
    /// reclaims blobs asks here, so a new kind of value decides whether it
    /// holds one before anything compiles.
    pub fn held_blob(&self) -> Option<&BlobRef> {
        match self {
            Self::Blob(blob) => Some(blob),
            Self::Bool(_)
            | Self::Int(_)
            | Self::UInt(_)
            | Self::Float(_)
            | Self::Decimal(_)
            | Self::BigInt(_)
            | Self::Text(_)
            | Self::Bytes(_)
            | Self::Date(_)
            | Self::Timestamp(_)
            | Self::Entity(_)
            | Self::Name(_)
            | Self::Secret(_)
            | Self::Stamp(_) => None,
        }
    }

    pub fn kind(&self) -> ValueKind {
        match self {
            Self::Bool(_) => ValueKind::Bool,
            Self::Int(_) => ValueKind::Int,
            Self::UInt(_) => ValueKind::UInt,
            Self::Float(_) => ValueKind::Float,
            Self::Decimal(_) => ValueKind::Decimal,
            Self::BigInt(_) => ValueKind::BigInt,
            Self::Text(_) => ValueKind::Text,
            Self::Bytes(_) => ValueKind::Bytes,
            Self::Date(_) => ValueKind::Date,
            Self::Timestamp(_) => ValueKind::Timestamp,
            Self::Entity(_) => ValueKind::Entity,
            Self::Name(_) => ValueKind::Name,
            Self::Blob(_) => ValueKind::Blob,
            Self::Secret(_) => ValueKind::Secret,
            Self::Stamp(_) => ValueKind::Stamp,
        }
    }
}

impl ValueKind {
    /// Whether values of this kind have an ordered key
    /// ([`Value::ordered_key`]), so an ordered, interval or multikey index
    /// may key them. Floats, decimals and big integers have no key order
    /// here, and blobs and secrets are references, never keys.
    pub const fn is_ordered(self) -> bool {
        match self {
            Self::Bool
            | Self::Int
            | Self::UInt
            | Self::Text
            | Self::Bytes
            | Self::Date
            | Self::Timestamp
            | Self::Entity
            | Self::Name
            | Self::Stamp => true,
            Self::Float | Self::Decimal | Self::BigInt | Self::Blob | Self::Secret => false,
        }
    }
}

impl Value {
    /// The value's ordered key: its kind's wire tag, then its
    /// [`encode_key`] bytes, so two kinds never interleave and one kind's
    /// keys sort as its values do; `None` exactly when its kind is not
    /// [`ValueKind::is_ordered`].
    pub fn ordered_key(&self) -> Option<Vec<u8>> {
        fn tagged<T: OrderedKey>(tag: u8, value: &T) -> Vec<u8> {
            let bytes = encode_key(value);
            let mut key = Vec::with_capacity(bytes.as_bytes().len().saturating_add(1));
            key.push(tag);
            key.extend_from_slice(bytes.as_bytes());
            key
        }
        let tag = self.kind().wire_tag();
        Some(match self {
            Self::Bool(value) => tagged(tag, value),
            Self::Int(value) => tagged(tag, value),
            Self::UInt(value) => tagged(tag, value),
            Self::Text(value) => tagged(tag, value),
            Self::Bytes(value) => tagged(tag, value),
            Self::Date(value) => tagged(tag, value),
            Self::Timestamp(value) => tagged(tag, value),
            Self::Entity(value) => tagged(tag, value),
            Self::Name(value) => tagged(tag, &**value),
            Self::Stamp(value) => tagged(tag, value),
            Self::Float(_)
            | Self::Decimal(_)
            | Self::BigInt(_)
            | Self::Blob(_)
            | Self::Secret(_) => return None,
        })
    }
}

impl WorthBinaryValue for ValueKind {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("worth.value_kind", 1);
    const MIN_WIRE_BYTES: usize = 1;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.write_tag_u8(self.wire_tag());
        Ok(())
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        Self::from_tag(input.read_tag_u8()?)
    }
}

impl WorthBinaryValue for Value {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("worth.value", 1);
    const MIN_WIRE_BYTES: usize = 2;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.write(&self.kind())?;
        match self {
            Self::Bool(value) => out.write(value),
            Self::Int(value) => out.write(value),
            Self::UInt(value) => out.write(value),
            Self::Float(value) => out.write(value),
            Self::Decimal(value) => out.write(&**value),
            Self::BigInt(value) => out.write(&**value),
            Self::Text(value) => out.write(value),
            Self::Bytes(value) => out.write(value),
            Self::Date(value) => out.write(value),
            Self::Timestamp(value) => out.write(value),
            Self::Entity(value) => out.write(value),
            Self::Name(value) => out.write(&**value),
            Self::Blob(value) => out.write(&**value),
            Self::Secret(value) => out.write(&**value),
            Self::Stamp(value) => out.write(value),
        }
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        Ok(match input.read::<ValueKind>()? {
            ValueKind::Bool => Self::Bool(input.read()?),
            ValueKind::Int => Self::Int(input.read()?),
            ValueKind::UInt => Self::UInt(input.read()?),
            ValueKind::Float => Self::Float(input.read()?),
            ValueKind::Decimal => Self::decimal(input.read()?),
            ValueKind::BigInt => Self::big_int(input.read()?),
            ValueKind::Text => Self::Text(input.read()?),
            ValueKind::Bytes => Self::Bytes(input.read()?),
            ValueKind::Date => Self::Date(input.read()?),
            ValueKind::Timestamp => Self::Timestamp(input.read()?),
            ValueKind::Entity => Self::Entity(input.read()?),
            ValueKind::Name => Self::name(input.read()?),
            ValueKind::Blob => Self::blob(input.read()?),
            ValueKind::Secret => Self::secret(input.read()?),
            ValueKind::Stamp => Self::Stamp(input.read()?),
        })
    }
}
