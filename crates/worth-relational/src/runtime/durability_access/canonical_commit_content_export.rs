//! The content referenced by an exact authored change, read at its result root.

use std::collections::BTreeSet;
use worth_execution::ExecutionRequest;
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
use crate::facade::history::RelationalCommitIdentity;
use crate::history::data::CanonicalCommitEnvelope;

impl DurabilityAccess<'_> {
    /// Capture every payload the change introduces or names, including a
    /// payload already present in the commit's predecessor directory.
    pub fn canonical_commit_content(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        commit: &RelationalCommitIdentity,
        basis: &AdmittedRelationalBranchBasis,
    ) -> Result<Vec<RelationalContentFrame>, Denial> {
        if basis.identity().runtime_instance_id() != self.runtime.runtime_instance_id()
            || basis.observation().version_id() != commit.version_id()
            || basis.identity().branch_id() != commit.authoring_branch()
        {
            return Err(Denial::EncodingInconsistency);
        }
        let envelope = self
            .runtime
            .history()
            .demand_commit_envelope(execution, commit.commit_id())
            .map_err(Denial::Execution)?
            .ok_or(Denial::HistoryNotResident)?;
        let directory = basis.owner_inner().root.retained_content();
        referenced_content(execution, &envelope)?
            .into_iter()
            .map(|id| directory.find(execution, id)?.ok_or(Denial::MissingContent))
            .collect()
    }
}

/// The canonical patch grammar supplies actual retained values, including
/// whole-aspect births and individual field changes.
fn referenced_content(
    execution: &ExecutionRequest<'_, '_>,
    envelope: &CanonicalCommitEnvelope,
) -> Result<BTreeSet<ContentRefId>, Denial> {
    let mut identities = BTreeSet::new();
    crate::content::control::run(execution, |control| {
        let mut visit = |value: &AspectValue| -> Result<(), Denial> {
            control.checkpoint(1)?;
            if let AspectValue::ContentRef(id) = value {
                identities.insert(*id);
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
    })?;
    Ok(identities)
}

/// Read the content references of a checked Native archive frame.
pub fn canonical_commit_content_references(
    execution: &ExecutionRequest<'_, '_>,
    commit: &ReadmittedCanonicalCommit,
) -> Result<BTreeSet<ContentRefId>, Denial> {
    referenced_content(execution, commit.envelope())
}
