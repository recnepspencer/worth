//! Full derived-selection validation at checkpoint import, never ordinary maintenance.
use super::super::projected_field_values::*;
use crate::contracts::durability::data::recovery_errors::{DurabilityError, DurabilityErrorOwnerPort as _};
use crate::contracts::durability::data::recovery_stop::RelationalRecoveryStop;
use crate::contracts::indexes::data::basis_checkpoint::IndexBasisCheckpoint;
use crate::contracts::history::data::coordinates::BranchId;
use crate::branch::indexes::data::DerivedIndexGeneration;
use crate::branch::runtime::state::subsystems::history::HistorySubsystem;
use crate::runtime::state::subsystems::indexing::IndexingState;
use worth_relational_branch::internal_port::visibility::materialization::read_records::projection::view::VisibilityProjectionView;
use std::collections::BTreeMap;
use worth_relational_branch::internal_port::branch::root_snapshot_custody::VisibilityProjectionViewOwnerPort as _;
use worth_relational_branch::internal_port::indexes::data::relation_join_index::RelationJoinIndexOwnerPort as _;

#[derive(Debug)]
pub struct CheckpointIndexProjections {
    context:
        worth_relational_branch::internal_port::visibility::materialization::read_records::projection::checkpoint_context::CheckpointProjectionContext,
}

impl CheckpointIndexProjections {
    pub fn from_context(
        context: worth_relational_branch::internal_port::visibility::materialization::read_records::projection::checkpoint_context::CheckpointProjectionContext,
    ) -> Self {
        Self { context }
    }

    pub fn context(
        &self,
    ) -> &worth_relational_branch::internal_port::visibility::materialization::read_records::projection::checkpoint_context::CheckpointProjectionContext
{
        &self.context
    }
}

pub fn verify_checkpoint_index_bases(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    indexes: &IndexingState,
    bases: &[IndexBasisCheckpoint],
    projections: &CheckpointIndexProjections,
    roots: &BTreeMap<
        crate::contracts::history::data::coordinates::CommitId,
        std::sync::Arc<worth_relational_branch::internal_port::branch::root::RelationalBranchRoot>,
    >,
) -> Result<(), RelationalRecoveryStop> {
    crate::contracts::storage::substrate::maintenance::reconstruction::ReconstructionLane::enter_reconstruction(|lane| {
        for basis in bases {
            let root = roots
                .get(&basis.commit)
                .ok_or_else(|| corrupt("index basis has no selected checkpoint root"))?;
            let selection = root.admit_checkpoint_projection(lane, execution, &basis.branch)?;
            let projection = projections.context.project(lane, selection);
            verify_basis(lane, execution, indexes, basis, projection.view())?;
        }
        Ok(())
    })
}
pub fn verify_basis(
    lane: &crate::contracts::storage::substrate::maintenance::reconstruction::ReconstructionLane<
        '_,
    >,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    indexes: &IndexingState,
    basis: &IndexBasisCheckpoint,
    projection: &VisibilityProjectionView,
) -> Result<(), RelationalRecoveryStop> {
    let lease = match execution.allocation_policy() {
        worth_execution::ExecutionAllocationPolicy::Execution(lease) => Some(lease),
        worth_execution::ExecutionAllocationPolicy::SystemAllocation => None,
    };
    let work = crate::contracts::execution::request_work::RequestWorkBudget::new();
    let root = projection
        .selected_root()
        .ok_or_else(|| corrupt("index checkpoint root is unavailable"))?;
    if projection.version_id() != basis.version
        || root.commit_id() != Some(basis.commit)
        || root.schema_authority().schema_version() != basis.schema
    {
        return Err(corrupt("index basis mismatches selected checkpoint root").into());
    }
    let source = IndexProjectionSource::selected(projection);
    for (index, generation) in basis
        .bindings
        .iter()
        .map(|(index, generation)| (index, Some(generation)))
        .chain(basis.empty.iter().map(|index| (index, None)))
    {
        let definition = indexes
            .definition(*index)
            .ok_or_else(|| corrupt("index basis definition is unavailable"))?;
        let mut expected = super::execute_index_packets(
            lane,
            execution,
            &source,
            super::plan_index_packets(vec![definition.as_ref().clone()]),
            lease,
            Some(&work),
        )
        .map_err(|denial| {
            let crate::contracts::indexes::data::execution_denial::DerivedIndexExecutionDenialKind::Cause(cause) = denial.kind;
            RelationalRecoveryStop::from(cause)
        })?;
        let expected = expected
            .pop()
            .and_then(|(_, result)| result.entries)
            .ok_or_else(|| corrupt("checkpoint index projection is unavailable"))?;
        let agrees = if let Some(generation) = generation {
            indexes
                .checkpoint_generation(*generation)
                .is_some_and(|generation| generation.entries == expected)
        } else {
            use worth_relational_branch::internal_port::indexes::data::DerivedIndexEntries as E;
            match &expected {
                E::EntityField(rows) => rows.is_empty(),
                E::RelationField(rows) => rows.is_empty(),
                E::RelatedEntityOrdering(rows) => rows.is_empty(),
                E::IncomingRelationFieldAggregate(rows) => rows.is_empty(),
                E::RelationJoin(rows) => {
                    rows.is_empty()
                        && rows.legs().is_some_and(|legs| {
                            legs.left.relation_count() == 0 && legs.right.relation_count() == 0
                        })
                }
            }
        };
        if !agrees {
            return Err(
                corrupt("checkpoint index selection differs from its authoritative root").into(),
            );
        }
    }
    Ok(())
}

/// Verify the selected root and index bindings of an authenticated cold
/// `derived_indexes` checkpoint member using headers and catalog lookups
/// (`proofs/lean/lazy_cold_reopen/`). This reads no cold region pages.
pub fn verify_basis_headers(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    history: &HistorySubsystem,
    indexes: &IndexingState,
    basis: &IndexBasisCheckpoint,
    projection: &VisibilityProjectionView,
    retired_fork_parent: &dyn Fn(&BranchId) -> Option<BranchId>,
) -> Result<(), RelationalRecoveryStop> {
    let root = projection
        .selected_root()
        .ok_or_else(|| corrupt("index checkpoint root is unavailable"))?;
    if projection.version_id() != basis.version
        || root.commit_id() != Some(basis.commit)
        || root.schema_authority().schema_version() != basis.schema
    {
        return Err(corrupt("index basis mismatches selected checkpoint root").into());
    }
    for (index, generation_id) in &basis.bindings {
        crate::contracts::durability::data::recovery_stop::account_work(execution, 1)?;
        let definition = indexes
            .definition(*index)
            .ok_or_else(|| corrupt("index basis definition is unavailable"))?;
        let Some(generation) = indexes.checkpoint_generation(*generation_id) else {
            return Err(
                corrupt("checkpoint index selection differs from its authoritative root").into(),
            );
        };
        if generation.index_id != *index
            || generation.applicability.version_id > basis.version
            || generation.applicability.schema_version != basis.schema
        {
            return Err(
                corrupt("checkpoint index selection differs from its authoritative root").into(),
            );
        }
        validate_checkpoint_binding_lineage(
            execution,
            history,
            &basis.branch,
            definition.branch_scoped,
            &generation,
            retired_fork_parent,
        )?;
    }
    for index in &basis.empty {
        crate::contracts::durability::data::recovery_stop::account_work(execution, 1)?;
        if indexes.definition(*index).is_none() {
            return Err(corrupt("index basis definition is unavailable").into());
        }
    }
    Ok(())
}

/// A carried binding joins two independently admitted checkpoint headers.
pub(crate) fn validate_checkpoint_binding_lineage(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    history: &HistorySubsystem,
    branch: &BranchId,
    branch_scoped: bool,
    generation: &DerivedIndexGeneration,
    retired_fork_parent: &dyn Fn(&BranchId) -> Option<BranchId>,
) -> Result<(), RelationalRecoveryStop> {
    let applies = &generation.applicability;
    let authoring_branch = history.validate_recovered_scoped_index_basis(
        execution,
        branch,
        generation.source_commit_id,
        applies.version_id,
        applies.schema_version,
    )?;
    // The validated commit proves its author's scope. A generation built
    // in another branch's scope needs the exact fork-source lineage as well.
    if branch_scoped
        && &applies.branch_id != branch
        && applies.branch_id != authoring_branch
        && !history.recovered_index_basis_inherits_scope(
            execution,
            branch,
            &applies.branch_id,
            retired_fork_parent,
        )?
    {
        return Err(corrupt(
            "checkpoint index binding is outside the branch's fork-source lineage",
        )
        .into());
    }
    Ok(())
}

fn corrupt(detail: &str) -> DurabilityError {
    DurabilityError::corrupt_checkpoint(detail)
}
