//! Whether a row is visible, and which of its fields it discloses.

use super::{FieldMask, RowShape};
use worth_id::BranchId;

use super::FieldPolicy;
use crate::facts::{Ability, Rights};
pub use crate::kernel::FieldAccess;
use crate::kernel::{field_access, field_bits, FieldBits, DOMAIN_SLOTS};
use crate::rebac::{AbilityTable, Access};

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
    pub(super) fn from_rights(rights: Rights, shape: &RowShape) -> Self {
        let mut disclosed = FieldMask::clear(shape.len());
        let mut revealable = FieldMask::clear(shape.len());
        let mut sealed = FieldMask::clear(shape.len());
        let visible = rights.contains(Ability::Read);
        if visible {
            // The rights number their own domain abilities, so a capability
            // field resolves against exactly what they hold.
            let table = AbilityTable::default().declare(rights);
            let mask = table.mask(&rights);
            for (field, &policy) in shape.policies().iter().enumerate() {
                let slot = match policy {
                    FieldPolicy::Capability(id) => table.slot(id),
                    FieldPolicy::Open | FieldPolicy::Sensitive | FieldPolicy::Secret => {
                        DOMAIN_SLOTS
                    }
                };
                let bits = field_bits(policy, mask, slot);
                if bits.disclosed {
                    disclosed.set(field);
                }
                if bits.revealable {
                    revealable.set(field);
                }
                if bits.sealed {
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

    /// The disclosure of a record that belongs to `branch` as a whole (a
    /// home record, a commit's account) to the audience of `access`: no
    /// row grant reaches it, so the rights the audience holds on the branch
    /// itself decide its visibility (read) and each field as its policy
    /// asks, exactly as a row's rights decide a row's. The one way a branch
    /// record is disclosed.
    pub fn for_branch(access: &Access<'_>, branch: BranchId, shape: &RowShape) -> Self {
        Self::from_rights(access.rights_on_branch(branch), shape)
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

    /// What the audience may observe of `field`: the one decision every
    /// field accessor matches on (projection and optional presence alike),
    /// so none re-derives it from the masks. Withheld outside the row and
    /// on a hidden row.
    pub fn field_access(&self, field: usize) -> FieldAccess {
        field_access(self.visible, self.bits(field))
    }

    /// The disclosure bits of `field`; all clear outside the row.
    fn bits(&self, field: usize) -> FieldBits {
        FieldBits {
            disclosed: self.disclosed.influence_bit(field),
            revealable: self.revealable.influence_bit(field),
            sealed: self.sealed.influence_bit(field),
        }
    }
}
