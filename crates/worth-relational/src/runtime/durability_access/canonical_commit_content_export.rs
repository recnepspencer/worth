//! The content referenced by an exact authored change, read at its result root.

use worth_execution::{
    ExecutionAllocationDenialClass, ExecutionArray, ExecutionOrderedMap, ExecutionOrderedMapDenial,
    ExecutionRequest, ExecutionRequestArrayBuilder, ExecutionRequestArrayDenial,
};
use worth_foundational::facade::{AspectValue, ContentRefId};
use worth_relational_branch::internal_port::branch::basis::AdmittedRelationalBranchBasisFieldsPort as _;
use worth_relational_contracts::internal_port::publication::patch::data::published_authoritative_patch::{
    PublishedAuthoritativePatchOperation as Operation, PublishedAuthoritativePatchOwnerPort as _,
    PublishedAuthoritativePatchValue as Value,
};

use super::DurabilityAccess;
use crate::facade::branch::AdmittedRelationalBranchBasis;
use crate::facade::content::{RelationalContentDenial as Denial, RelationalContentFrame};
use crate::facade::durability::ReadmittedCanonicalCommit;
use crate::history::data::CanonicalCommitEnvelope;
use crate::history::data::CommitId;

impl DurabilityAccess<'_> {
    /// Capture every payload the change introduces or names, from the
    /// directory of `basis`: the commit's own result, or a later one of its
    /// branch that still holds them. A payload it no longer holds refuses.
    pub fn canonical_commit_content(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        commit: CommitId,
        basis: &AdmittedRelationalBranchBasis,
    ) -> Result<ExecutionArray<RelationalContentFrame>, Denial> {
        if basis.identity().runtime_instance_id() != self.runtime.runtime_instance_id() {
            return Err(Denial::EncodingInconsistency);
        }
        let envelope = self
            .runtime
            .history()
            .demand_commit_envelope(execution, commit)
            .map_err(Denial::Execution)?
            .ok_or(Denial::HistoryNotResident)?;
        let directory = basis.owner_inner().root.retained_content();
        let mut references = ExecutionOrderedMap::default();
        collect_content_references(execution, &envelope, &mut references)?;
        let mut frames = ExecutionRequestArrayBuilder::allocate(*execution, references.len())
            .map_err(array_denial)?;
        for &id in references.keys() {
            let frame = directory
                .find(execution, id)?
                .ok_or(Denial::MissingContent)?;
            frames.push(frame).map_err(array_denial)?;
        }
        frames.seal().map_err(array_denial)
    }
}

/// The canonical patch grammar supplies actual retained values, including
/// whole-aspect births and individual field changes.
fn collect_content_references(
    execution: &ExecutionRequest<'_, '_>,
    envelope: &CanonicalCommitEnvelope,
    identities: &mut ExecutionOrderedMap<ContentRefId, ()>,
) -> Result<(), Denial> {
    crate::content::control::run(execution, |control| {
        let mut visit = |value: &AspectValue| -> Result<(), Denial> {
            control.checkpoint(1)?;
            if let AspectValue::ContentRef(id) = value {
                if !identities.contains_key(id) {
                    identities
                        .insert_cloned_native_for_request(id, &(), *execution)
                        .map_err(map_denial)?;
                }
            }
            Ok(())
        };
        for patch in &envelope.patch.authoritative_record_patches {
            for operation in patch.authoritative_patch.full_grammar_operations() {
                match operation {
                    Operation::WholeAspectSet {
                        value: Value::Scalar(value),
                        ..
                    } => visit(value)?,
                    Operation::WholeAspectSet {
                        value: Value::Struct(value),
                        ..
                    } => {
                        for (_, value) in value.fields() {
                            visit(value)?;
                        }
                    }
                    Operation::FieldLevelPatch { field_sets, .. } => {
                        for field in field_sets {
                            visit(&field.value)?;
                        }
                    }
                    Operation::WholeAspectClear { .. } => {}
                }
            }
        }
        Ok(())
    })
}

pub(super) fn extend_content_references(
    execution: &ExecutionRequest<'_, '_>,
    commit: &ReadmittedCanonicalCommit,
    references: &mut ExecutionOrderedMap<ContentRefId, ()>,
) -> Result<(), Denial> {
    collect_content_references(execution, commit.envelope(), references)
}

pub(super) fn array_denial(cause: ExecutionRequestArrayDenial) -> Denial {
    match cause {
        ExecutionRequestArrayDenial::Request(cause) => Denial::Execution(cause.into()),
        ExecutionRequestArrayDenial::Allocation(cause) => allocation_denial(cause),
    }
}

pub(super) fn map_denial(cause: ExecutionOrderedMapDenial) -> Denial {
    match cause {
        ExecutionOrderedMapDenial::Request(cause) => Denial::Execution(cause.into()),
        ExecutionOrderedMapDenial::Allocation(cause) => allocation_denial(cause),
        ExecutionOrderedMapDenial::CapacityOverflow => Denial::ArithmeticOverflow,
    }
}

fn allocation_denial(cause: worth_execution::ExecutionAllocationDenial) -> Denial {
    match cause.classify() {
        ExecutionAllocationDenialClass::Request(cause) => Denial::Execution(cause.into()),
        _ => Denial::Execution(
            crate::facade::transactions::RelationalExecutionDenialCause::AllocationFailed,
        ),
    }
}
