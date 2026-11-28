//! Entity aspect patches resolve through the validated proposal's exact native binding.
use super::preparation::ProjectionInputs;
use super::{collection::TouchCollection, *};
use worth_foundational::facade::{
    AspectBinding, AspectContract, AspectShape, ContractValidatedAspectValueView,
    ContractValidationInput, PortableAspectPatchOperation as Op, StructAspectValue,
};
use worth_relational_contracts::internal_port::transactions::data::intents::mutation_intent::EntityMutationIntent;
use worth_relational_storage::internal_port::storage::overlay::current_access::CurrentPartitionAccess;
use worth_relational_storage::internal_port::storage::overlay::working_state::WorkingState;

pub(super) fn project<'p>(
    inputs: &ProjectionInputs<'p, '_>,
    intent: &'p EntityMutationIntent,
    sink: &mut TouchCollection<'p, '_>,
    work: &mut ValidatedMutationTouchProjectionWork,
) -> Result<(), ValidatedMutationTouchProjectionError> {
    let EntityMutationIntent::ApplyAspectPatch(spec) = intent else {
        unreachable!(/* Proof: preparation::run dispatches only EntityMutationIntent::ApplyAspectPatch to this receiver. */ )
    };
    work.owner_state_lookups += 1;
    let kind = inputs
        .before
        .get_current_partition(spec.entity_id.partition_id)
        .and_then(|p| p.entity_arena().get(&spec.entity_id))
        .and_then(|r| r.kind_id())
        .ok_or(ValidatedMutationTouchProjectionError::MissingEntityKind(
            spec.entity_id,
        ))?;
    for operation in spec.aspect_patch.operations() {
        (sink.checkpoint)(1)?;
        if let Op::PatchFields {
            basis,
            selected_fields,
            ..
        } = operation
        {
            for field in selected_fields {
                sink.selected_field(kind, basis, field);
                if let Some(error) = sink.failure.take() {
                    return Err(error);
                }
            }
            continue;
        }
        let basis = operation.basis();
        if let Some(plan) = inputs.schema.entity_aspect_plan(kind) {
            (sink.checkpoint)(plan.executable_bindings.len() as u64)?;
        }
        let binding = inputs
            .schema
            .entity_aspect_plan(kind)
            .filter(|p| p.kind_id == kind)
            .and_then(|p| {
                let mut bindings = p
                    .executable_bindings
                    .iter()
                    .filter(|b| b.contract.key() == basis.key());
                let b = bindings.next()?;
                (bindings.next().is_none()
                    && matches!(b.target, AspectBinding::EntityField { .. })
                    && b.contract.identity() == basis.identity()
                    && b.contract.revision() == basis.revision())
                .then_some(b)
            });
        let Some(binding) = binding else {
            sink.insert(ValidatedMutationTouch::UnrepresentableEntityMutation { kind });
            continue;
        };
        let contract = &binding.contract;
        (sink.checkpoint)(contract.semantic_byte_width() as u64)?;
        if let (
            AspectShape::Scalar(_),
            AspectBinding::EntityField { field },
            Op::SetWhole {
                value: ContractValidationInput::Scalar(_),
                ..
            },
        ) = (contract.shape(), &binding.target, operation)
        {
            // This is the sole actual bound field, including equal authored sets.
            // Clearing a scalar parent is not an ordinary field-write grant.
            sink.selected_field(kind, basis, field);
            if let Some(error) = sink.failure.take() {
                return Err(error);
            }
            continue;
        }
        let AspectShape::Struct(shape) = contract.shape() else {
            sink.insert(ValidatedMutationTouch::UnrepresentableEntityMutation { kind });
            continue;
        };
        work.owner_state_lookups += 2;
        let before = aspect(inputs.before, spec.entity_id, contract);
        let after = aspect(inputs.after, spec.entity_id, contract);
        let (Ok(before), Ok(after)) = (before, after) else {
            sink.insert(ValidatedMutationTouch::UnrepresentableEntityMutation { kind });
            continue;
        };
        let supplied = match operation {
            Op::SetWhole {
                value: ContractValidationInput::Struct(value),
                ..
            } => Some(value),
            Op::ClearWhole { .. } => None,
            _ => {
                sink.insert(ValidatedMutationTouch::UnrepresentableEntityMutation { kind });
                continue;
            }
        };
        // A clear on an absent optional aspect still requires the installed
        // removal grant. The shape supplies the grant's field roster.
        let fields = before
            .into_iter()
            .flat_map(StructAspectValue::fields)
            .chain(supplied.into_iter().flat_map(StructAspectValue::fields))
            .map(|(field, _)| field)
            .chain(
                (before.is_none()
                    && matches!(operation, Op::ClearWhole { .. })
                    && contract.absence() == worth_foundational::facade::AbsenceLaw::Optional)
                    .then_some(shape.fields())
                    .into_iter()
                    .flatten()
                    .map(|field| field.key()),
            );
        sink.whole_field(ValidatedEntityStructTouch {
            kind,
            entity: spec.entity_id,
            contract,
            field: None,
            before_present: before.is_some(),
            after_present: after.is_some(),
        });
        for field in fields {
            if let Some(error) = sink.failure.take() {
                return Err(error);
            }
            sink.whole_field(ValidatedEntityStructTouch {
                kind,
                contract,
                entity: spec.entity_id,
                field: Some(field),
                before_present: before.is_some(),
                after_present: after.is_some(),
            });
        }
    }
    Ok(())
}
fn aspect<'a>(
    state: &'a WorkingState,
    entity: EntityId,
    contract: &AspectContract,
) -> Result<Option<&'a StructAspectValue>, ()> {
    let partition = state.get_current_partition(entity.partition_id).ok_or(())?;
    let record = partition.entity_arena().get(&entity).ok_or(())?;
    let _ = record; // exact identity/generation was checked by get above
    let extra = partition
        .entity_arena()
        .extra_at(worth_relational_storage::internal_port::storage::substrate::record_arena::kinds::slot_of::<
            worth_relational_storage::internal_port::storage::substrate::record_arena::kinds::EntityRecordKind,
        >(&entity))
        .ok_or(())?;
    let value = extra
        .authoritative_aspect_state()
        .and_then(|state| state.get(contract.key()));
    match value {
        None => Ok(None),
        Some(value) if value.contract() == contract => match value.view() {
            ContractValidatedAspectValueView::Struct(value) => Ok(Some(value)),
            _ => Err(()),
        },
        _ => Err(()),
    }
}
