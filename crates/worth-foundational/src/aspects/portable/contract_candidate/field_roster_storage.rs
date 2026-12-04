//! Concrete portable declaration backing; nested FieldKey storage is separate.
use super::{PortableAspectContract, PortableAspectShape, PortableFieldDeclaration};
use crate::allocation_layout::{live_vec_bytes, vec_bytes};
use crate::aspects::{AspectContract, AspectShape};

pub(super) fn bytes(capacity: usize) -> Option<usize> {
    vec_bytes::<PortableFieldDeclaration>(capacity)
}

impl PortableAspectContract {
    /// Retained backing of a new portable capture of this live definition.
    pub fn capture_retained_bytes(contract: &AspectContract) -> Option<usize> {
        let key = contract.key().owned_retained_bytes();
        let AspectShape::Struct(shape) = contract.shape() else {
            return Some(key);
        };
        let fields = Self::decode_field_roster_storage_bytes(shape.fields().len())?;
        shape
            .fields()
            .iter()
            .try_fold(key.checked_add(fields)?, |bytes, field| {
                bytes
                    .checked_add(field.key().owned_retained_bytes())?
                    .checked_add(
                        field
                            .record_format()
                            .map_or(0, |format| format.record.owned_retained_bytes()),
                    )
            })
    }

    pub fn owned_retained_bytes(&self) -> usize {
        let key = self.key.owned_retained_bytes();
        let PortableAspectShape::Struct(fields) = &self.shape else {
            return key;
        };
        fields.iter().fold(
            key.saturating_add(live_vec_bytes::<PortableFieldDeclaration>(
                fields.capacity(),
            )),
            |bytes, field| {
                bytes
                    .saturating_add(field.key.owned_retained_bytes())
                    .saturating_add(
                        field
                            .record_format
                            .as_ref()
                            .map_or(0, |format| format.record.owned_retained_bytes()),
                    )
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::super::field_declaration::PortableFieldRequirement;
    use super::*;
    use crate::aspects::portable::contract_candidate::{
        PortableAspectContract, PortableAspectEvolution, PortableAspectShape,
    };
    use crate::aspects::{
        AbsenceLaw, AspectContract, AspectContractRevision, AspectIdentity, AspectKey, FieldKey,
    };
    use crate::values::ScalarAspectType;

    #[test]
    fn roster_quote_uses_actual_private_slot_capacity_and_checks_layout_overflow() {
        for capacity in [0, 1, 3, 8, 17] {
            assert_eq!(
                PortableAspectContract::decode_field_roster_storage_bytes(capacity),
                Some(capacity * size_of::<PortableFieldDeclaration>())
            );
        }
        assert!(PortableAspectContract::decode_field_roster_storage_bytes(usize::MAX).is_none());
        let beyond_layout = (isize::MAX as usize / size_of::<PortableFieldDeclaration>()) + 1;
        assert!(PortableAspectContract::decode_field_roster_storage_bytes(beyond_layout).is_none());
    }

    #[test]
    fn field_count_excludes_spare_capacity_while_roster_quote_excludes_nested_keys() {
        let scalar = AspectContract::scalar(
            AspectKey::new("count").unwrap(),
            AspectIdentity(9),
            AspectContractRevision(1),
            ScalarAspectType::UInt64,
        );
        let mut candidate = PortableAspectContract::from_contract(&scalar);
        assert_eq!(candidate.struct_field_count(), 0);
        // A key whose own text backing is wide, so including nested key
        // storage would visibly change the roster quote.
        let name = "wide_key".repeat(64);
        let mut fields = Vec::with_capacity(8);
        fields.push(PortableFieldDeclaration {
            key: FieldKey::new(name).unwrap(),
            value_type: ScalarAspectType::UInt64,
            requirement: PortableFieldRequirement::Required,
            absence: AbsenceLaw::Required,
            evolution: PortableAspectEvolution::Frozen,
            codec: None,
            record_format: None,
        });
        let capacity = fields.capacity();
        assert!(fields[0].key.owned_retained_bytes() >= 512);
        candidate.shape = PortableAspectShape::Struct(fields);
        assert_eq!(candidate.struct_field_count(), 1);
        assert_eq!(
            PortableAspectContract::decode_field_roster_storage_bytes(capacity),
            Some(capacity * size_of::<PortableFieldDeclaration>())
        );
    }
}
