//! Whether a row is visible, and which of its fields it discloses.

use super::{FieldMask, FieldPolicy, RowShape};
use crate::facts::{Ability, Rights};

/// The disclosure of one row to one audience: its visibility, the fields that
/// may influence the audience's observations, the secret fields released
/// for revealing, and those shown only as their summary. A hidden row
/// discloses no field.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct RowDisclosure {
    visible: bool,
    disclosed: FieldMask,
    revealable: FieldMask,
    sealed: FieldMask,
}

impl RowDisclosure {
    /// The disclosure `rights` earn over a row of `shape`.
    pub(crate) fn from_rights(rights: Rights, shape: &RowShape) -> Self {
        let mut disclosed = FieldMask::clear(shape.len());
        let mut revealable = FieldMask::clear(shape.len());
        let mut sealed = FieldMask::clear(shape.len());
        let visible = rights.contains(Ability::Read);
        if visible {
            for (field, policy) in shape.policies().iter().enumerate() {
                if policy.discloses(rights) {
                    disclosed.set(field);
                }
                if policy.reveals(rights) {
                    revealable.set(field);
                } else if *policy == FieldPolicy::Secret {
                    sealed.set(field);
                }
            }
        }
        Self {
            visible,
            disclosed,
            revealable,
            sealed,
        }
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    /// The influence bits: fields the audience may observe.
    pub fn field_mask(&self) -> &FieldMask {
        &self.disclosed
    }

    /// Secret fields whose sealed envelope the audience may open.
    pub fn reveal_mask(&self) -> &FieldMask {
        &self.revealable
    }

    /// Secret fields the audience sees only as their summary: disclosed, but
    /// not released for revealing.
    pub(crate) fn sealed_mask(&self) -> &FieldMask {
        &self.sealed
    }
}
