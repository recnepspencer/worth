//! Field shapes of the canonical scalars.

use worth_authz::FieldPolicy;
use worth_id::Stamp;
use worth_value::{
    BigInt, CanonicalF32, CanonicalF64, CivilDate, Decimal, PersistentNameId, SecretEnvelope,
    SecretField, Timestamp, TypeFingerprint, Value, ValueKind, WorthBinaryValue,
};

use super::binary32::exact_binary32;
use super::{kind_mismatch, FieldShape, FieldType};
use crate::Error;

/// A scalar stored as its own `Value` variant, built by `$make`.
macro_rules! direct_field {
    ($($ty:ty => $variant:ident($make:path), $shape:expr;)*) => {$(
        impl FieldType for $ty {
            const SHAPE: FieldShape = $shape;
            const IDENTITY: TypeFingerprint = <$ty as WorthBinaryValue>::FINGERPRINT;

            fn to_value(self) -> Result<Value, Error> {
                Ok($make(self))
            }

            fn from_value(value: &Value) -> Result<Self, Error> {
                let Value::$variant(inner) = value else {
                    return Err(kind_mismatch(ValueKind::$variant, value));
                };
                Ok(<$ty>::clone(inner))
            }
        }
    )*};
}

direct_field! {
    bool => Bool(Value::Bool), FieldShape::stored(ValueKind::Bool).keyed().key_domain();
    i64 => Int(Value::Int), FieldShape::stored(ValueKind::Int).keyed().key_domain();
    u64 => UInt(Value::UInt), FieldShape::stored(ValueKind::UInt).keyed().key_domain();
    CanonicalF64 => Float(Value::Float), FieldShape::stored(ValueKind::Float);
    Decimal => Decimal(Value::decimal), FieldShape::stored(ValueKind::Decimal);
    BigInt => BigInt(Value::big_int), FieldShape::stored(ValueKind::BigInt);
    CivilDate => Date(Value::Date), FieldShape::stored(ValueKind::Date).keyed().key_domain();
    Timestamp => Timestamp(Value::Timestamp), FieldShape::stored(ValueKind::Timestamp).keyed().key_domain();
    PersistentNameId => Name(Value::name), FieldShape::stored(ValueKind::Name).keyed().key_domain();
    Stamp => Stamp(Value::Stamp), FieldShape::stored(ValueKind::Stamp).keyed().key_domain();
}

/// A narrower integer stored widened, refused on read if out of range.
macro_rules! narrow_int {
    ($($ty:ty => $variant:ident($wide:ty);)*) => {$(
        impl FieldType for $ty {
            const SHAPE: FieldShape = FieldShape::stored(ValueKind::$variant).keyed().key_domain();
            const IDENTITY: TypeFingerprint = <$ty as WorthBinaryValue>::FINGERPRINT;

            fn to_value(self) -> Result<Value, Error> {
                Ok(Value::$variant(<$wide>::from(self)))
            }

            fn from_value(value: &Value) -> Result<Self, Error> {
                let Value::$variant(wide) = value else {
                    return Err(kind_mismatch(ValueKind::$variant, value));
                };
                <$ty>::try_from(*wide).map_err(|_| {
                    Error::Value(worth_value::Error::OutOfRange { what: stringify!($ty) })
                })
            }
        }
    )*};
}

narrow_int! {
    i8 => Int(i64);
    i16 => Int(i64);
    i32 => Int(i64);
    u8 => UInt(u64);
    u16 => UInt(u64);
    u32 => UInt(u64);
}

impl FieldType for CanonicalF32 {
    const SHAPE: FieldShape = FieldShape::stored(ValueKind::Float);
    const IDENTITY: TypeFingerprint = <Self as WorthBinaryValue>::FINGERPRINT;

    fn to_value(self) -> Result<Value, Error> {
        Ok(Value::Float(CanonicalF64::from_f64(f64::from(
            self.to_f32(),
        ))?))
    }

    /// Accepts only values a binary32 holds exactly.
    fn from_value(value: &Value) -> Result<Self, Error> {
        let Value::Float(wide) = value else {
            return Err(kind_mismatch(ValueKind::Float, value));
        };
        match exact_binary32(wide.to_f64()).map(CanonicalF32::from_f32) {
            Some(narrow) if CanonicalF64::from_f64(f64::from(narrow.to_f32()))? == *wide => {
                Ok(narrow)
            }
            Some(_) | None => Err(Error::Value(worth_value::Error::OutOfRange {
                what: "CanonicalF32",
            })),
        }
    }
}

const SECRET: FieldShape = FieldShape::stored(ValueKind::Secret).disclosed(FieldPolicy::Secret);

/// A sealed secret: rows disclose its summary. The summary cannot be
/// written back; a write stores an envelope sealed through key custody.
impl<T: FieldType + WorthBinaryValue> FieldType for SecretField<T> {
    const SHAPE: FieldShape = SECRET;
    const IDENTITY: TypeFingerprint = TypeFingerprint::__derived_new("worth.secret_field", 1)
        .__derived_field("plaintext", T::IDENTITY);

    fn to_value(self) -> Result<Value, Error> {
        Err(Error::invalid(
            "SecretField",
            "a secret's read projection cannot be written; write the field from an action input of type SecretEnvelope, sealed through key custody",
        ))
    }

    fn from_value(value: &Value) -> Result<Self, Error> {
        let Value::Secret(envelope) = value else {
            return Err(kind_mismatch(ValueKind::Secret, value));
        };
        Ok(SecretField::from_envelope(envelope))
    }
}

/// The write side of a secret field: an envelope already sealed through key
/// custody, with the same stored shape as the [`SecretField`] rows disclose.
impl FieldType for SecretEnvelope {
    const SHAPE: FieldShape = SECRET;
    const IDENTITY: TypeFingerprint = TypeFingerprint::__derived_new("worth.secret_envelope", 1);

    fn to_value(self) -> Result<Value, Error> {
        Ok(Value::secret(self))
    }

    fn from_value(value: &Value) -> Result<Self, Error> {
        let Value::Secret(envelope) = value else {
            return Err(kind_mismatch(ValueKind::Secret, value));
        };
        Ok(SecretEnvelope::clone(envelope))
    }
}

/// The commit's stored answer for an exact entity name in the use's
/// disclosure scope. An undisclosed piece makes the entire answer opaque.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NameStanding {
    /// Exactly one live descendant.
    Live,
    /// Several live descendants. The use needs a choice.
    Choose,
    /// The disclosed lineage has no live descendant.
    Retired,
    /// No complete, disclosed answer is available.
    Unresolved,
}

impl FieldType for NameStanding {
    const SHAPE: FieldShape = FieldShape::stored(ValueKind::UInt);
    const IDENTITY: TypeFingerprint = TypeFingerprint::__derived_new("worth.name_standing", 1);

    fn to_value(self) -> Result<Value, Error> {
        Ok(Value::UInt(match self {
            Self::Unresolved => 0,
            Self::Live => 1,
            Self::Choose => 2,
            Self::Retired => 3,
        }))
    }

    fn from_value(value: &Value) -> Result<Self, Error> {
        match u64::from_value(value)? {
            0 => Ok(Self::Unresolved),
            1 => Ok(Self::Live),
            2 => Ok(Self::Choose),
            3 => Ok(Self::Retired),
            _ => Err(Error::invalid("name standing", "unknown standing")),
        }
    }
}

impl FieldType for worth_id::ScopeKey {
    const SHAPE: FieldShape = FieldShape::stored(ValueKind::UInt);
    const IDENTITY: TypeFingerprint = <Self as WorthBinaryValue>::FINGERPRINT;

    fn to_value(self) -> Result<Value, Error> {
        Ok(Value::UInt(self.get()))
    }

    fn from_value(value: &Value) -> Result<Self, Error> {
        Ok(Self::__from_raw_storage(u64::from_value(value)?))
    }
}

/// A declared secret field type and the plaintext it seals.
// v2-guard: law-trait
pub trait SecretSlot: FieldType {
    type Plain: WorthBinaryValue + zeroize::Zeroize;
}

impl<T: FieldType + WorthBinaryValue + zeroize::Zeroize> SecretSlot for SecretField<T> {
    type Plain = T;
}

impl<T: FieldType + WorthBinaryValue + zeroize::Zeroize> SecretSlot for Option<SecretField<T>> {
    type Plain = T;
}
