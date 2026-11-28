//! Construct one row's attach and update intents from resolved defaults.
use std::collections::BTreeMap;
use worth_foundational::facade::{
    AspectFieldLocator, AspectShape, AspectValue, AuthoritativeRecordAspectState,
    ContractValidationInput, FieldKey, PortableAspectContractBasis, PortableAspectPatchOperation,
    PortableRecordAspectPatch, StructAspectValue,
};
use worth_query_execution::facade::primary_graph::WorthQueryPrimaryGraphInstallationDenial;
use worth_relational::facade::{
    identity::EntityId,
    transactions::{
        ApplyEntityAspectPatchIntent, AspectFieldPatch, EntityMutationIntent, MutationIntent,
        UpdateEntityFieldsIntent, WorkerIntentBatch,
    },
};

use super::backfill::AspectDefaultGroup;
use super::backfill_admission::{retained_bytes_overflow, schema_denial};

pub(super) fn push_entity_backfill_intents(
    mut batch: WorkerIntentBatch,
    entity_id: EntityId,
    aspect_state: Option<&AuthoritativeRecordAspectState>,
    groups: &[AspectDefaultGroup],
) -> Result<WorkerIntentBatch, WorthQueryPrimaryGraphInstallationDenial> {
    let attach_count = groups
        .iter()
        .filter(|group| !aspect_state.is_some_and(|state| state.get(&group.aspect_key).is_some()))
        .count();
    let mut existing_aspect_fields: BTreeMap<AspectFieldLocator, AspectValue> = BTreeMap::new();
    let mut attach_ops: Vec<PortableAspectPatchOperation> = Vec::new();
    attach_ops
        .try_reserve_exact(attach_count)
        .map_err(|_| retained_bytes_overflow())?;

    for group in groups {
        let already_attached =
            aspect_state.is_some_and(|state| state.get(&group.aspect_key).is_some());
        if already_attached {
            for (locator, value) in &group.locators {
                existing_aspect_fields.insert(locator.clone(), value.clone());
            }
        } else {
            attach_ops.push(build_set_whole_operation(group)?);
        }
    }

    if !attach_ops.is_empty() {
        let patch = ApplyEntityAspectPatchIntent {
            mode: Default::default(),
            entity_id,
            aspect_patch: PortableRecordAspectPatch::new(attach_ops),
        };
        batch = batch.push(MutationIntent::Entity(
            EntityMutationIntent::ApplyAspectPatch(patch),
        ));
    }
    if !existing_aspect_fields.is_empty() {
        let update = UpdateEntityFieldsIntent {
            entity_id,
            fields: AspectFieldPatch::new(existing_aspect_fields).into(),
        };
        batch = batch.push(MutationIntent::Entity(EntityMutationIntent::UpdateFields(
            update,
        )));
    }
    Ok(batch)
}

fn build_set_whole_operation(
    group: &AspectDefaultGroup,
) -> Result<PortableAspectPatchOperation, WorthQueryPrimaryGraphInstallationDenial> {
    let basis = PortableAspectContractBasis::from_contract(&group.contract);
    let value = match group.contract.shape() {
        AspectShape::Struct(_) => {
            let mut entries: Vec<(FieldKey, AspectValue)> = Vec::new();
            entries
                .try_reserve_exact(group.locators.len())
                .map_err(|_| retained_bytes_overflow())?;
            for (locator, field_value) in &group.locators {
                let [field_key] = locator.field_path().fields() else {
                    return Err(schema_denial(format!(
                        "nested struct default path `{:?}` is not supported for aspect attachment",
                        locator.field_path()
                    )));
                };
                entries.push((field_key.clone(), field_value.clone()));
            }
            entries.sort_unstable_by(|left, right| left.0.cmp(&right.0));
            let struct_value = StructAspectValue::from_sorted_fields(entries.into_boxed_slice())
                .map_err(|cause| {
                    schema_denial(format!(
                        "failed to construct struct aspect default for `{:?}`: {cause:?}",
                        group.aspect_key
                    ))
                })?;
            ContractValidationInput::Struct(struct_value)
        }
        AspectShape::Scalar(_) | AspectShape::Opaque(_) | AspectShape::Reference(_) => {
            if group.locators.len() != 1 {
                return Err(schema_denial(format!(
                    "scalar aspect `{:?}` received {} defaults",
                    group.aspect_key,
                    group.locators.len()
                )));
            }
            let (_, scalar) = &group.locators[0];
            ContractValidationInput::Scalar(scalar.clone())
        }
    };
    Ok(PortableAspectPatchOperation::SetWhole { basis, value })
}
