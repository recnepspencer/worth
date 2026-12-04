//! Selection admission shared by materialized recovery and authenticated carry.
use super::super::projected_field_values::IndexProjectionSource;
use crate::branch::indexes::data::DerivedIndexGeneration;
use crate::branch::runtime::state::subsystems::history::HistorySubsystem;
use crate::contracts::durability::data::recovery_errors::{DurabilityError, DurabilityErrorOwnerPort as _};
use crate::contracts::durability::data::recovery_stop::{account_work, RelationalRecoveryStop};
use crate::contracts::history::data::coordinates::{BranchId, CommitId};
use crate::contracts::indexes::data::basis_checkpoint::IndexBasisCheckpoint;
use crate::contracts::indexes::data::definition::{DerivedIndexDefinition, DerivedIndexGenerationId, DerivedIndexId};
use crate::contracts::storage::substrate::maintenance::reconstruction::ReconstructionLane;
use crate::runtime::state::subsystems::indexing::IndexingState;
use std::collections::BTreeMap;
use std::sync::Arc;
use worth_execution::{ExecutionOrderedMap, ExecutionRequest};
use worth_relational_branch::internal_port::branch::root::RelationalBranchRoot;
use worth_relational_branch::internal_port::indexes::data::relation_join_index::RelationJoinIndexOwnerPort as _;
use worth_relational_branch::internal_port::indexes::retained_definition::RetainedDerivedIndexDefinition;
use worth_relational_branch::internal_port::visibility::materialization::read_records::projection::view::VisibilityProjectionView;

use crate::contracts::execution::request_work::RequestWorkBudget;
use worth_relational_branch::internal_port::visibility::materialization::read_records::projection::checkpoint_context::CheckpointProjectionContext;

pub(crate) struct AdmittedCheckpointIndexBasis<'a>(&'a IndexBasisCheckpoint);

impl<'a> AdmittedCheckpointIndexBasis<'a> {
    pub(crate) fn basis(self) -> &'a IndexBasisCheckpoint {
        self.0
    }
}

pub fn restore_eager_checkpoint_index_bases(
    lane: &ReconstructionLane<'_>,
    execution: &ExecutionRequest<'_, '_>,
    history: &HistorySubsystem,
    indexes: &mut IndexingState,
    bases: &[IndexBasisCheckpoint],
    projections: &CheckpointProjectionContext,
    roots: &BTreeMap<CommitId, Arc<RelationalBranchRoot>>,
) -> Result<(), RelationalRecoveryStop> {
    require_checkpoint_index_basis_order(execution, bases)?;
    for basis in bases {
        let root = roots
            .get(&basis.commit)
            .ok_or_else(|| corrupt("index basis has no selected checkpoint root"))?;
        let selection = root.admit_checkpoint_projection(lane, execution, &basis.branch)?;
        let projection = projections.project(lane, selection);
        if root.commit_id() != Some(basis.commit)
            || projection.view().version_id() != basis.version
            || root.schema_authority().schema_version() != basis.schema
        {
            return Err(corrupt("index basis mismatches selected checkpoint root").into());
        }
        let admitted = admit_checkpoint_index_basis(
            execution,
            history,
            CheckpointIndexCatalog::Restored(indexes),
            basis,
            Some(EagerIndexVerification {
                lane,
                projection: projection.view(),
                work: RequestWorkBudget::new(),
            }),
        )?;
        indexes.restore_basis_selection(admitted);
    }
    Ok(())
}

pub fn restore_authenticated_checkpoint_index_basis(
    execution: &ExecutionRequest<'_, '_>,
    history: &HistorySubsystem,
    indexes: &mut IndexingState,
    basis: &IndexBasisCheckpoint,
) -> Result<(), RelationalRecoveryStop> {
    let admitted = admit_checkpoint_index_basis(
        execution,
        history,
        CheckpointIndexCatalog::Restored(indexes),
        basis,
        None,
    )?;
    indexes.restore_basis_selection(admitted);
    Ok(())
}

pub fn require_checkpoint_index_basis_order(
    execution: &ExecutionRequest<'_, '_>,
    bases: &[IndexBasisCheckpoint],
) -> Result<(), RelationalRecoveryStop> {
    for pair in bases.windows(2) {
        account_work(execution, 1)?;
        if (&pair[0].branch, pair[0].version) >= (&pair[1].branch, pair[1].version) {
            return Err(corrupt("unordered checkpoint index basis").into());
        }
    }
    Ok(())
}

pub(crate) enum CheckpointIndexCatalog<'a> {
    Restored(&'a IndexingState),
    Captured {
        definitions: &'a [RetainedDerivedIndexDefinition],
        generations:
            &'a ExecutionOrderedMap<DerivedIndexGenerationId, &'a Arc<DerivedIndexGeneration>>,
    },
}

impl CheckpointIndexCatalog<'_> {
    fn definition(&self, index: DerivedIndexId) -> Option<&DerivedIndexDefinition> {
        match self {
            Self::Restored(state) => state.definition(index),
            Self::Captured { definitions, .. } => {
                definitions.iter().find(|item| item.index_id == index)
            }
        }
        .map(AsRef::as_ref)
    }

    fn generation(&self, id: DerivedIndexGenerationId) -> Option<Arc<DerivedIndexGeneration>> {
        match self {
            Self::Restored(state) => state.checkpoint_generation(id),
            Self::Captured { generations, .. } => generations
                .get(&id)
                .map(|generation| Arc::clone(generation)),
        }
    }
}

pub(crate) struct EagerIndexVerification<'a, 'lane> {
    lane: &'a ReconstructionLane<'lane>,
    projection: &'a VisibilityProjectionView,
    work: RequestWorkBudget,
}

/// The same admitted commit, definition, binding affinity and fork provenance
/// are required for all paths. Eager recovery also compares materialized rows.
pub(crate) fn admit_checkpoint_index_basis<'basis>(
    execution: &ExecutionRequest<'_, '_>,
    history: &HistorySubsystem,
    catalog: CheckpointIndexCatalog<'_>,
    basis: &'basis IndexBasisCheckpoint,
    eager: Option<EagerIndexVerification<'_, '_>>,
) -> Result<AdmittedCheckpointIndexBasis<'basis>, RelationalRecoveryStop> {
    account_work(execution, 1)?;
    history.validate_recovered_scoped_index_basis(
        execution,
        &basis.branch,
        basis.commit,
        basis.version,
        basis.schema,
    )?;
    let mut last = None;
    for (index, generation) in &basis.bindings {
        account_work(execution, 1)?;
        if last.is_some_and(|last| last >= *index) {
            return Err(corrupt("unordered checkpoint index bindings").into());
        }
        last = Some(*index);
        let definition = catalog
            .definition(*index)
            .ok_or_else(|| corrupt("index basis definition is unavailable"))?;
        let generation = catalog
            .generation(*generation)
            .ok_or_else(|| corrupt("index basis generation is unavailable"))?;
        if generation.index_id != *index
            || generation.applicability.version_id > basis.version
            || generation.applicability.schema_version != basis.schema
        {
            return Err(corrupt("index basis binding has inconsistent affinity").into());
        }
        validate_checkpoint_binding_lineage(
            execution,
            history,
            &basis.branch,
            definition.branch_scoped,
            &generation,
        )?;
        if let Some(eager) = &eager {
            verify_index_content(eager, execution, definition, Some(&generation))?;
        }
    }
    let mut last = None;
    for index in &basis.empty {
        account_work(execution, 1)?;
        if last.is_some_and(|last| last >= *index) {
            return Err(corrupt("unordered checkpoint empty index selections").into());
        }
        last = Some(*index);
        if basis
            .bindings
            .binary_search_by_key(index, |(bound, _)| *bound)
            .is_ok()
        {
            return Err(corrupt("checkpoint index is both bound and empty").into());
        }
        let definition = catalog
            .definition(*index)
            .ok_or_else(|| corrupt("index basis definition is unavailable"))?;
        if let Some(eager) = &eager {
            verify_index_content(eager, execution, definition, None)?;
        }
    }
    Ok(AdmittedCheckpointIndexBasis(basis))
}

fn verify_index_content(
    eager: &EagerIndexVerification<'_, '_>,
    execution: &ExecutionRequest<'_, '_>,
    definition: &DerivedIndexDefinition,
    generation: Option<&DerivedIndexGeneration>,
) -> Result<(), RelationalRecoveryStop> {
    let lease = match execution.allocation_policy() {
        worth_execution::ExecutionAllocationPolicy::Execution(lease) => Some(lease),
        worth_execution::ExecutionAllocationPolicy::SystemAllocation => None,
    };
    let source = IndexProjectionSource::selected(eager.projection);
    let mut expected = super::execute_index_packets(
        eager.lane,
        execution,
        &source,
        super::plan_index_packets(vec![definition.clone()]),
        lease,
        Some(&eager.work),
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
        generation.entries == expected
    } else {
        use worth_relational_branch::internal_port::indexes::data::DerivedIndexEntries as E;
        match &expected {
            E::EntityField(rows) => rows.is_empty(),
            E::RelationField(rows) => rows.is_empty(),
            E::RelatedEntityOrdering(rows) => rows.is_empty(),
            E::IncomingRelationFieldAggregate(rows) => rows.is_empty(),
            E::RelationReachability(closure) => closure.is_empty(),
            E::AuthorizationPathMaterialization(path) => path.is_empty(),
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
    Ok(())
}

/// A carried binding joins two independently admitted checkpoint headers.
fn validate_checkpoint_binding_lineage(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    history: &HistorySubsystem,
    branch: &BranchId,
    branch_scoped: bool,
    generation: &DerivedIndexGeneration,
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
        && !history.recovered_lineage_contains(execution, branch, &applies.branch_id)?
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
