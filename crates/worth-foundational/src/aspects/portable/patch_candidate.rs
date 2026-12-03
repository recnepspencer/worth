use serde::{Deserialize, Serialize};

use super::PortableAspectContractBasis;
use crate::aspects::{ContractValidationInput, FieldKey};
use crate::values::AspectValue;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortableRecordAspectPatch {
    operations: Vec<PortableAspectPatchOperation>,
}

impl PortableRecordAspectPatch {
    pub fn new(operations: impl IntoIterator<Item = PortableAspectPatchOperation>) -> Self {
        Self {
            operations: operations.into_iter().collect(),
        }
    }

    /// Checked heap of an independent Clone, including nested owned data.
    /// No source Vec/String spare capacity is copied or included.
    pub fn clone_allocation_bytes(&self) -> Option<usize> {
        self.clone_storage_bytes(false)
    }

    /// Cloned owned rosters plus shared immutable backing retained by their
    /// independent successor. Source Vec/String spare capacity is not copied.
    pub fn clone_retained_storage_bytes(&self) -> Option<usize> {
        self.clone_storage_bytes(true)
    }

    fn clone_storage_bytes(&self, retain_shared: bool) -> Option<usize> {
        let mut bytes =
            std::alloc::Layout::array::<PortableAspectPatchOperation>(self.operations.len())
                .ok()?
                .size();
        for operation in &self.operations {
            bytes = bytes.checked_add(operation.clone_storage_bytes(retain_shared)?)?;
        }
        Some(bytes)
    }

    pub fn operations(&self) -> &[PortableAspectPatchOperation] {
        &self.operations
    }

    pub fn is_empty(&self) -> bool {
        self.operations.is_empty()
    }

    pub(crate) fn into_operations(self) -> Vec<PortableAspectPatchOperation> {
        self.operations
    }

    pub fn owned_allocation_capacity_bytes(&self) -> usize {
        self.operations.iter().fold(
            self.operations
                .capacity()
                .saturating_mul(std::mem::size_of::<PortableAspectPatchOperation>()),
            |bytes, operation| bytes.saturating_add(operation.owned_allocation_capacity_bytes()),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PortableAspectPatchOperation {
    SetWhole {
        basis: PortableAspectContractBasis,
        value: ContractValidationInput,
    },
    ClearWhole {
        basis: PortableAspectContractBasis,
    },
    PatchFields {
        basis: PortableAspectContractBasis,
        selected_fields: Vec<FieldKey>,
        field_sets: Vec<PortableAspectFieldSet>,
        field_clears: Vec<FieldKey>,
    },
}

impl PortableAspectPatchOperation {
    fn clone_storage_bytes(&self, retain_shared: bool) -> Option<usize> {
        let key = self.basis().key();
        let basis = if retain_shared {
            key.owned_allocation_capacity_bytes()
        } else {
            key.as_str().len()
        };
        match self {
            Self::SetWhole { value, .. } => basis.checked_add(if retain_shared {
                value.clone_retained_storage_bytes()?
            } else {
                value.clone_allocation_bytes()?
            }),
            Self::ClearWhole { .. } => Some(basis),
            Self::PatchFields {
                selected_fields,
                field_sets,
                field_clears,
                ..
            } => {
                let mut bytes = basis
                    .checked_add(
                        std::alloc::Layout::array::<FieldKey>(selected_fields.len())
                            .ok()?
                            .size(),
                    )?
                    .checked_add(
                        std::alloc::Layout::array::<PortableAspectFieldSet>(field_sets.len())
                            .ok()?
                            .size(),
                    )?
                    .checked_add(
                        std::alloc::Layout::array::<FieldKey>(field_clears.len())
                            .ok()?
                            .size(),
                    )?;
                let key_bytes = |key: &FieldKey| {
                    if retain_shared {
                        key.owned_allocation_capacity_bytes()
                    } else {
                        key.as_str().len()
                    }
                };
                for key in selected_fields.iter().chain(field_clears) {
                    bytes = bytes.checked_add(key_bytes(key))?;
                }
                for field in field_sets {
                    bytes = bytes.checked_add(key_bytes(&field.field))?.checked_add(
                        if retain_shared {
                            field.value.clone_retained_storage_bytes()?
                        } else {
                            field.value.clone_allocation_bytes()?
                        },
                    )?;
                }
                Some(bytes)
            }
        }
    }

    pub fn basis(&self) -> &PortableAspectContractBasis {
        match self {
            Self::SetWhole { basis, .. }
            | Self::ClearWhole { basis }
            | Self::PatchFields { basis, .. } => basis,
        }
    }

    fn owned_allocation_capacity_bytes(&self) -> usize {
        let basis = self.basis().owned_allocation_capacity_bytes();
        match self {
            Self::SetWhole { value, .. } => {
                basis.saturating_add(value.owned_allocation_capacity_bytes())
            }
            Self::ClearWhole { .. } => basis,
            Self::PatchFields {
                selected_fields,
                field_sets,
                field_clears,
                ..
            } => basis
                .saturating_add(field_key_vector_bytes(
                    selected_fields,
                    selected_fields.capacity(),
                ))
                .saturating_add(
                    field_sets.iter().fold(
                        field_sets
                            .capacity()
                            .saturating_mul(std::mem::size_of::<PortableAspectFieldSet>()),
                        |bytes, field| {
                            bytes
                                .saturating_add(field.field.owned_allocation_capacity_bytes())
                                .saturating_add(field.value.owned_allocation_capacity_bytes())
                        },
                    ),
                )
                .saturating_add(field_key_vector_bytes(
                    field_clears,
                    field_clears.capacity(),
                )),
        }
    }
}

fn field_key_vector_bytes(fields: &[FieldKey], capacity: usize) -> usize {
    fields.iter().fold(
        capacity.saturating_mul(std::mem::size_of::<FieldKey>()),
        |bytes, field| bytes.saturating_add(field.owned_allocation_capacity_bytes()),
    )
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortableAspectFieldSet {
    field: FieldKey,
    value: AspectValue,
}

impl PortableAspectFieldSet {
    pub fn new(field: FieldKey, value: AspectValue) -> Self {
        Self { field, value }
    }

    pub fn field(&self) -> &FieldKey {
        &self.field
    }

    pub fn value(&self) -> &AspectValue {
        &self.value
    }

    pub(crate) fn into_parts(self) -> (FieldKey, AspectValue) {
        (self.field, self.value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aspects::{AspectContractRevision, AspectIdentity, AspectKey};

    #[test]
    fn retained_clone_funds_shared_keys_and_copied_rosters() {
        let basis = PortableAspectContractBasis::new(
            AspectKey::new("settings").unwrap(),
            AspectIdentity(1),
            AspectContractRevision(1),
        );
        let set = FieldKey::new("set").unwrap();
        let clear = FieldKey::new("clear").unwrap();
        for operation in [
            PortableAspectPatchOperation::ClearWhole {
                basis: basis.clone(),
            },
            PortableAspectPatchOperation::PatchFields {
                basis,
                selected_fields: vec![set.clone(), clear.clone()],
                field_sets: vec![PortableAspectFieldSet::new(set, AspectValue::Bool(true))],
                field_clears: vec![clear],
            },
        ] {
            let patch = PortableRecordAspectPatch::new([operation]);
            assert!(
                patch.clone_retained_storage_bytes().unwrap()
                    >= patch.clone().owned_allocation_capacity_bytes()
            );
        }
    }
}
