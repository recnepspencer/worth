use crate::authority::mutation::outcomes::MutationAspectPatch;
use crate::authority::mutation::outcomes::MutationOutcome;
use crate::authority::mutation::record_changes::allocate_entity_with_extra;
use crate::authority::mutation::MutationWorkspace;
use crate::contracts::identity::data::record_ids::EntityId;
use crate::contracts::schema::data::aspect_contracts::lowered_plan::LoweredAspectContractPlan;
use crate::contracts::transactions::data::aspect_field_patch::AspectFieldPatch;
use crate::contracts::transactions::data::outcomes::conflict_class::record_aspect_patch_denial::{
    RecordAspectPatchDenial, RecordAspectPatchTarget,
};
use crate::contracts::transactions::data::outcomes::transaction_commit_error::TransactionCommitError;
use crate::contracts::transactions::data::outcomes::transaction_commit_error::TransactionCommitErrorOwnerPort as _;
use crate::contracts::transactions::data::primitives::EntitySpec;
use worth_foundational::facade::{PortablePatchReadmissionPurpose, SecretCustodyDenial};
use worth_relational_storage::internal_port::storage::substrate::record_arena::values::extra::EntityExtra;

use super::field_authoring_candidate::FieldAuthoringDomain;
use super::record_aspect_patch;

pub(super) fn apply<'a>(
    spec: &'a EntitySpec,
    workspace: &mut MutationWorkspace<'a>,
) -> Result<
    MutationOutcome,
    crate::contracts::transactions::data::outcomes::transaction_commit_error::TransactionCommitError,
>{
    let version_id = workspace.version_id();
    let target = RecordAspectPatchTarget::EntityCreation {
        kind_id: spec.kind_id,
    };
    let execution = workspace.execution();
    let plan = workspace.entity_aspect_plan(spec.kind_id);
    let ordinary = if spec.fields.secret_fields().is_none() {
        Some(prepare_payload(&execution, &spec.fields, plan, target)?)
    } else {
        None
    };
    let mut published = None;
    let entity_id = workspace.with_context(|context| {
        let entity_id = allocate_entity_with_extra(
            &context.execution,
            context.state,
            context.record_allocations,
            version_id,
            spec.partition_id,
            spec.kind_id,
            |entity_id| {
                let (patch, extra) = match ordinary {
                    Some(prepared) => prepared,
                    None => {
                        let fields = seal_fields(&spec.fields, entity_id, target)?;
                        prepare_payload(&execution, &fields, plan, target)?
                    }
                };
                published = record_aspect_patch::published_patch(patch);
                Ok(extra)
            },
        )?;
        context
            .state
            .mark_entity_slot_touched_for_request(
                entity_id.partition_id,
                entity_id.slot_index(),
                &context.execution,
            )
            .map_err(|cause| {
                crate::contracts::transactions::data::outcomes::transaction_commit_error::TransactionCommitError::execution(cause.into())
            })?;
        Ok::<_, crate::contracts::transactions::data::outcomes::transaction_commit_error::TransactionCommitError>(entity_id)
    })?;
    workspace.register_created_entity(
        spec.partition_id,
        spec.kind_id,
        &spec.client_key,
        entity_id,
    )?;
    MutationOutcome::entity_created(&workspace.execution(), entity_id, spec.kind_id, published)
}

fn prepare_payload(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    fields: &AspectFieldPatch,
    plan: Option<&LoweredAspectContractPlan>,
    target: RecordAspectPatchTarget,
) -> Result<(MutationAspectPatch, EntityExtra), TransactionCommitError> {
    let patch = record_aspect_patch::readmit_field_authoring(
        execution,
        fields,
        PortablePatchReadmissionPurpose::RecordCreation,
        plan,
        target,
        FieldAuthoringDomain::Entity,
    )?;
    let extra = record_aspect_patch::apply_entity(execution, None, &patch, target)?;
    Ok((patch, extra))
}

fn seal_fields(
    fields: &AspectFieldPatch,
    entity: EntityId,
    target: RecordAspectPatchTarget,
) -> Result<AspectFieldPatch, TransactionCommitError> {
    let Some(secrets) = fields.secret_fields() else {
        return Err(secret_denial(
            target,
            RecordAspectPatchDenial::UnsealedSecretField,
        ));
    };
    let mut encoded: std::collections::BTreeMap<_, _> = fields
        .iter()
        .map(|(locator, value)| (locator.clone(), value.clone()))
        .collect();
    for (locator, pending) in secrets {
        if encoded.contains_key(locator) {
            return Err(secret_denial(
                target,
                RecordAspectPatchDenial::UnsealedSecretField,
            ));
        }
        let sealed = pending.seal(entity, locator).map_err(|cause| {
            let denial = match cause {
                SecretCustodyDenial::KmsUnavailable(_) => RecordAspectPatchDenial::KmsUnavailable,
                _ => RecordAspectPatchDenial::UnsealedSecretField,
            };
            secret_denial(target, denial)
        })?;
        encoded.insert(locator.clone(), sealed);
    }
    Ok(AspectFieldPatch::new(encoded))
}

fn secret_denial(
    target: RecordAspectPatchTarget,
    denial: RecordAspectPatchDenial,
) -> TransactionCommitError {
    record_aspect_patch::conflict(target, denial).into()
}
