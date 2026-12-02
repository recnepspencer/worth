//! Judge extra deleted entities against the authenticated owned-child closure.
use super::*;
use branch::branch::basis::{
    AdmittedRelationalBranchBasis, AdmittedRelationalBranchBasisFieldsPort as _,
};
use branch::branch::structural_state::StructuralStateView;
use contracts::identity::data::primitives::VersionId;
use contracts::publication::{
    data::{
        authored_retirement_refusal::AuthoredRetirementRefusal,
        publication_error::{PublicationError, PublicationErrorOwnerPort as _},
    },
    patch::data::record_structural_change::RecordStructuralChange,
};
use contracts::transactions::data::{
    intents::mutation_intent::{MutationIntent, RelationMutationIntent},
    primitives::RecordRef,
};
use std::collections::BTreeSet;
use worth_execution::{ExecutionRequest, MapKernelContext};

pub(super) fn require(
    envelope: &CanonicalCommitEnvelopeBody,
    execution: &ExecutionRequest<'_, '_>,
    basis: &AdmittedRelationalBranchBasis,
    targets: impl Iterator<Item = EntityId>,
    context: &mut MapKernelContext<'_, '_>,
) -> Result<(), TransactionCommitError> {
    let checkpoint = |context: &mut MapKernelContext<'_, '_>, work| {
        contracts::execution::request_stage::checkpoint(context, work).map_err(origin_request)
    };
    let mut roots = BTreeSet::new();
    for target in targets {
        checkpoint(context, 1 + u64::from((roots.len() + 1).ilog2()))?;
        roots.insert(target);
    }
    let mut extra = BTreeSet::new();
    for patch in &envelope.patch.authoritative_record_patches {
        checkpoint(context, 1 + u64::from((roots.len() + 1).ilog2()))?;
        if let RecordRef::Entity(id) = patch.target
            && patch.structural_change == RecordStructuralChange::Deleted
            && !roots.contains(&id)
        {
            checkpoint(context, 1 + u64::from((extra.len() + 1).ilog2()))?;
            extra.insert(id);
        }
    }
    if extra.is_empty() {
        return Ok(());
    }

    let root = &basis.owner_inner().root;
    let view = StructuralStateView::new(
        basis,
        VersionId(root.axes().map_or(0, |axes| axes.storage_version)),
    );
    let mut moved_edges = BTreeSet::new();
    for intent in &envelope.merged_plan.merged_intents {
        checkpoint(context, 1 + u64::from((moved_edges.len() + 1).ilog2()))?;
        if let MutationIntent::Relation(RelationMutationIntent::UpdateEndpoints(moved)) = intent {
            moved_edges.insert(moved.relation_id);
        }
    }
    let descendants =
        worth_relational_mutation::internal_port::mvcc::transaction::owned_cascade::retirement_descendants(
            execution, root.schema_authority().registry(), &view, roots, &extra, &moved_edges,
        )?;
    for id in extra {
        checkpoint(context, 1 + u64::from((descendants.len() + 1).ilog2()))?;
        if !descendants.contains(&id) {
            return Err(TransactionCommitError::publication(
                PublicationError::authored_retirement(
                    AuthoredRetirementRefusal::ExtraEntity,
                    RecordRef::Entity(id),
                ),
            ));
        }
    }
    Ok(())
}
