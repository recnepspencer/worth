//! How each field of a row is disclosed.

use crate::facts::{Ability, Rights};

/// What a visible row discloses of one field.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum FieldPolicy {
    /// Disclosed whenever the row is visible.
    Open,
    /// Disclosed only with [`Ability::ReadSensitive`]; otherwise withheld.
    Sensitive,
    /// A sealed secret: a visible row shows its summary, and the sealed
    /// envelope is released for revealing only with both [`Ability::Read`]
    /// and [`Ability::Reveal`].
    Secret,
}

impl FieldPolicy {
    /// Whether a visible row holding `rights` discloses this field at all.
    pub(crate) fn discloses(self, rights: Rights) -> bool {
        match self {
            Self::Open | Self::Secret => true,
            Self::Sensitive => rights.contains(Ability::ReadSensitive),
        }
    }

    /// Whether a visible row holding `rights` releases this field for
    /// revealing.
    pub(crate) fn reveals(self, rights: Rights) -> bool {
        self == Self::Secret && rights.contains(Ability::Reveal)
    }
}

/// The disclosure policy of every field of one kind of row, in column order.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct RowShape {
    fields: Vec<FieldPolicy>,
}

impl RowShape {
    pub fn new(fields: impl IntoIterator<Item = FieldPolicy>) -> Self {
        Self {
            fields: fields.into_iter().collect(),
        }
    }

    pub fn len(&self) -> usize {
        self.fields.len()
    }

    pub fn is_empty(&self) -> bool {
        self.fields.is_empty()
    }

    pub fn policy(&self, field: usize) -> Option<FieldPolicy> {
        self.fields.get(field).copied()
    }

    pub(crate) fn policies(&self) -> &[FieldPolicy] {
        &self.fields
    }
}
