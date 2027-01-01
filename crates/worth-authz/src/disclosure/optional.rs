//! Optional fields under disclosure: present, absent, or withheld, and a
//! withheld field never tells which of the first two it is.

use worth_value::{ColumnReader, ColumnWriter, TypeFingerprint, Value, WorthBinaryValue};

impl<T: WorthBinaryValue> WorthBinaryValue for DisclosedOptional<T> {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("worth.disclosed", 1)
        .__derived_variant(0, "Absent")
        .__derived_variant(1, "Withheld")
        .__derived_variant(2, "Present")
        .__derived_field("value", T::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 1;
    fn encode(&self, out: &mut ColumnWriter) -> Result<(), worth_value::Error> {
        match self {
            Self::Absent => out.write_tag_u8(0),
            Self::Withheld => out.write_tag_u8(1),
            Self::Present(value) => {
                out.write_tag_u8(2);
                out.write(value)?;
            }
        }
        Ok(())
    }
    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, worth_value::Error> {
        match input.read_tag_u8()? {
            0 => Ok(Self::Absent),
            1 => Ok(Self::Withheld),
            2 => Ok(Self::Present(input.read()?)),
            tag => Err(worth_value::Error::UnknownTag { tag: tag.into() }),
        }
    }
}

use super::{DisclosedField, RowDisclosure};
use crate::kernel::FieldAccess;

/// What the audience observes of an optional field. `Withheld` covers both
/// a value and its absence, so an audience that may not observe the field
/// cannot learn whether it is set.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum DisclosedOptional<T> {
    /// The field is disclosed and holds a value.
    Present(T),
    /// The field is disclosed and holds nothing.
    Absent,
    /// The audience may not observe the field, set or not.
    Withheld,
}

impl DisclosedOptional<Value> {
    /// The field this verdict discloses, `None` when it holds nothing: a
    /// present secret is one the audience may reveal (it reads a secret
    /// only when it may), so it is revealable.
    pub fn into_field(self) -> Option<DisclosedField> {
        match self {
            Self::Present(Value::Secret(envelope)) => Some(DisclosedField::Revealable(envelope)),
            Self::Present(value) => Some(DisclosedField::Value(value)),
            Self::Absent => None,
            Self::Withheld => Some(DisclosedField::Withheld),
        }
    }
}

impl<T> DisclosedOptional<T> {
    /// The disclosed value, when there is one.
    pub fn present(self) -> Option<T> {
        match self {
            Self::Present(value) => Some(value),
            Self::Absent | Self::Withheld => None,
        }
    }

    /// Whether the field may influence the audience's observations.
    pub fn influence_bit(&self) -> bool {
        !matches!(self, Self::Withheld)
    }
}

impl RowDisclosure {
    /// The optional field `field` as the audience observes it. `read` is
    /// called only when the row is visible and the field disclosed, so a
    /// withheld field's presence is never even read. A secret field yields
    /// its value only to an audience that may reveal it: one that sees just
    /// its summary gets `Withheld`, so neither the value nor whether it is
    /// set escapes through this accessor.
    pub fn optional<T>(
        &self,
        field: usize,
        read: impl FnOnce() -> Option<T>,
    ) -> DisclosedOptional<T> {
        match self.field_access(field) {
            FieldAccess::Withheld | FieldAccess::Sealed => DisclosedOptional::Withheld,
            FieldAccess::Revealable | FieldAccess::Observed => {
                read().map_or(DisclosedOptional::Absent, DisclosedOptional::Present)
            }
        }
    }
}
