//! Endpoint grammar shares the original allocation and appends only declared operations.
use crate::execution::denial_cause::RelationalExecutionDenialCause as Cause;
use crate::identity::data::EntityId;
use crate::schema::data::{AspectBinding, LoweredAspectContractPlan};
use worth_foundational::facade::{
    AspectValue, ContractValidationInput, PortableAspectContractBasis, PortableAspectPatchOperation,
};

pub fn append(
    operations: &mut Vec<PortableAspectPatchOperation>,
    funding: &mut Option<worth_execution::ExecutionMemoryReservation>,
    plan: Option<&LoweredAspectContractPlan>,
    source: EntityId,
    target: EntityId,
    mut resize: impl FnMut(
        &mut Option<worth_execution::ExecutionMemoryReservation>,
        u64,
    ) -> Result<(), Cause>,
) -> Result<(), Cause> {
    let Some(plan) = plan else {
        return Ok(());
    };
    let mut count = 0usize;
    let mut keys = 0u64;
    for binding in &plan.executable_bindings {
        if matches!(
            binding.target,
            AspectBinding::RelationSourceEndpoint | AspectBinding::RelationTargetEndpoint
        ) {
            count = count.checked_add(1).ok_or(Cause::ChargedBytesOverflow)?;
            keys = keys
                .checked_add(
                    u64::try_from(binding.aspect_key().owned_retained_bytes())
                        .map_err(|_| Cause::ChargedBytesOverflow)?,
                )
                .ok_or(Cause::ChargedBytesOverflow)?;
        }
    }
    let length = operations
        .len()
        .checked_add(count)
        .ok_or(Cause::ChargedBytesOverflow)?;
    let old_capacity = operations.capacity();
    let grew = length > old_capacity;
    let old_backing = bytes(old_capacity)?;
    let new_backing = if grew { bytes(length)? } else { old_backing };
    let old_bill = funding
        .as_ref()
        .map_or(0, worth_execution::ExecutionMemoryReservation::bytes);
    let final_bill = old_bill
        .checked_add(keys)
        .and_then(|n| n.checked_add(new_backing.checked_sub(old_backing)?))
        .ok_or(Cause::ChargedBytesOverflow)?;
    let peak = final_bill
        .checked_add(if grew { old_backing } else { 0 })
        .ok_or(Cause::ChargedBytesOverflow)?;
    resize(funding, peak)?;
    operations.reserve_exact(count);
    for binding in &plan.executable_bindings {
        let endpoint = match binding.target {
            AspectBinding::RelationSourceEndpoint => source,
            AspectBinding::RelationTargetEndpoint => target,
            _ => continue,
        };
        operations.push(PortableAspectPatchOperation::SetWhole {
            basis: PortableAspectContractBasis::from_contract(&binding.contract),
            value: ContractValidationInput::Scalar(AspectValue::EntityRef(foundational_id(
                endpoint,
            ))),
        });
    }
    // reserve_exact's displaced buffer is gone before its overlap bill refunds.
    resize(funding, final_bill)?;
    Ok(())
}
fn bytes(count: usize) -> Result<u64, Cause> {
    worth_foundational::allocation_layout::vec_bytes::<PortableAspectPatchOperation>(count)
        .and_then(|bytes| u64::try_from(bytes).ok())
        .ok_or(Cause::ChargedBytesOverflow)
}
fn foundational_id(entity_id: EntityId) -> worth_foundational::facade::EntityId {
    worth_foundational::facade::EntityId {
        partition_id: worth_foundational::facade::PartitionId(entity_id.partition_id.as_u32()),
        local_slot: worth_foundational::facade::LocalSlot(entity_id.local_slot_value()),
        generation: worth_foundational::facade::Generation(entity_id.generation_value()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::data::{KindId, PartitionId};
    use crate::schema::data::{AspectContractPlanRevision, LoweredAspectContractBinding};
    use worth_foundational::facade::{
        AspectContract, AspectContractRevision, AspectIdentity, AspectKey,
        PortableRecordAspectPatch, ScalarAspectType,
    };

    use proptest::prelude::*;

    proptest! {
        #[test]
        fn endpoint_append_funds_retained_portable_backing(
            length in prop_oneof![Just(1), Just(7), Just(8), Just(15), Just(16), Just(24), Just(32), 1usize..8194],
            spare in 0usize..3,
        ) {
            let region = stats_alloc::Region::new(crate::TEST_ALLOCATOR);
            let plan = LoweredAspectContractPlan {
                kind_id: KindId(1),
                plan_revision: AspectContractPlanRevision(1),
                exclusion_groups: Vec::new(),
                executable_bindings: [LoweredAspectContractBinding {
                    contract: AspectContract::scalar(
                        AspectKey::new("s".repeat(length)).unwrap(),
                        AspectIdentity(1),
                        AspectContractRevision(1),
                        ScalarAspectType::EntityRef,
                    ),
                    target: AspectBinding::RelationSourceEndpoint,
                }]
                .into_iter()
                .collect(),
            };
            let source = EntityId::new(PartitionId::main(), 0, 1);
            let target = EntityId::new(PartitionId::main(), 1, 1);
            let mut operations = Vec::with_capacity(spare);
            let preexisting = operations.capacity() * std::mem::size_of::<PortableAspectPatchOperation>();
            let mut retained = 0;
            append(&mut operations, &mut None, Some(&plan), source, target, |_, bytes| {
                retained = bytes as usize;
                Ok(())
            }).unwrap();
            drop(plan);
            let patch = PortableRecordAspectPatch::new(operations);
            let stats = region.change();
            let actual = stats.bytes_allocated - stats.bytes_deallocated;
            const MAX_EXACT_SLACK: usize = 0;
            prop_assert_eq!(patch.owned_retained_bytes(), actual);
            prop_assert!(retained + preexisting >= actual);
            prop_assert!(retained + preexisting <= actual + MAX_EXACT_SLACK);
        }
    }
}
