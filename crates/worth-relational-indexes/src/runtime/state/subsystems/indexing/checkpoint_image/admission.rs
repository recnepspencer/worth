//! Validate decoded index data against the admitted definition and history basis.
use crate::branch::indexes::data::relation_join_index::RelationJoinIndexOwnerPort as _;
use crate::contracts::durability::data::recovery_errors::{
    DurabilityError, DurabilityErrorOwnerPort as _,
};

use crate::contracts::durability::data::recovery_stop::RelationalRecoveryStop;

pub fn require_checkpoint_generation_frontier(frontier: u64) -> Result<(), DurabilityError> {
    if frontier == 0 {
        return Err(DurabilityError::corrupt_checkpoint(
            "checkpoint index generation frontier is zero",
        ));
    }
    Ok(())
}

pub fn require_unique_checkpoint_generation(duplicate: bool) -> Result<(), DurabilityError> {
    if duplicate {
        return Err(DurabilityError::corrupt_checkpoint(
            "duplicate checkpoint index generation",
        ));
    }
    Ok(())
}

pub fn validate_checkpoint_generation(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    lane: &crate::contracts::storage::substrate::maintenance::reconstruction::ReconstructionLane<
        '_,
    >,
    generation: &crate::branch::indexes::data::DerivedIndexGeneration,
    definition: Option<&crate::contracts::indexes::data::definition::DerivedIndexDefinition>,
    history: &crate::branch::runtime::state::subsystems::history::HistorySubsystem,
    generation_frontier: u64,
) -> Result<(), RelationalRecoveryStop> {
    require_generation_affinity(generation)?;
    require_generation_below_frontier(generation.generation_id, generation_frontier)?;
    let definition = definition.ok_or_else(|| {
        DurabilityError::corrupt_checkpoint("checkpoint index generation has no definition")
    })?;
    use crate::branch::indexes::data::{DerivedIndexEntries as Entries, DerivedIndexKind as Kind};
    let matching_kind = matches!(
        (&definition.kind, &generation.entries),
        (Kind::EntityField { .. }, Entries::EntityField(_))
            | (Kind::RelationField { .. }, Entries::RelationField(_))
            | (
                Kind::RelatedEntityOrdering { .. },
                Entries::RelatedEntityOrdering(_)
            )
            | (Kind::RelationJoin(_), Entries::RelationJoin(_))
            | (
                Kind::IncomingRelationFieldAggregate { .. },
                Entries::IncomingRelationFieldAggregate(_)
            )
            | (
                Kind::RelationReachability { .. },
                Entries::RelationReachability(_)
            )
            | (
                Kind::AuthorizationPathMaterialization(_),
                Entries::AuthorizationPathMaterialization(_)
            )
    );
    if !matching_kind {
        return Err(DurabilityError::corrupt_checkpoint(
            "checkpoint index generation kind mismatches definition",
        )
        .into());
    }
    if let Entries::RelationJoin(index) = &generation.entries
        && !index.consistent_legs(lane)
    {
        return Err(DurabilityError::corrupt_checkpoint(
            "checkpoint join leg state is missing or inconsistent",
        )
        .into());
    }
    if let Entries::IncomingRelationFieldAggregate(index) = &generation.entries
        && !index.outgoing.consistent(lane)
    {
        return Err(DurabilityError::corrupt_checkpoint(
            "checkpoint aggregate source membership is inconsistent",
        )
        .into());
    }
    if let Entries::RelationReachability(closure) = &generation.entries
        && !closure.structurally_consistent(lane)
    {
        return Err(DurabilityError::corrupt_checkpoint(
            "checkpoint reachability closure orders or edges are inconsistent",
        )
        .into());
    }
    if let (Kind::AuthorizationPathMaterialization(path), Entries::AuthorizationPathMaterialization(index)) =
        (&definition.kind, &generation.entries)
        && (usize::from(index.steps()) != path.steps.len() || !index.structurally_consistent(lane))
    {
        return Err(DurabilityError::corrupt_checkpoint(
            "checkpoint path materialization shape, orders or edges are inconsistent",
        )
        .into());
    }
    let source = history
        .commit_artifact(generation.source_commit_id)
        .ok_or_else(|| {
            DurabilityError::corrupt_checkpoint("checkpoint index source commit is unavailable")
        })?;
    if source.version_id() != generation.applicability.version_id
        || source.schema_version() != generation.applicability.schema_version
    {
        return Err(DurabilityError::corrupt_checkpoint(
            "checkpoint index generation basis mismatches commit",
        )
        .into());
    }
    if definition.branch_scoped {
        history.validate_recovered_scoped_index_basis(
            execution,
            &generation.source_branch_id,
            generation.source_commit_id,
            generation.applicability.version_id,
            generation.applicability.schema_version,
        )?;
    }
    Ok(())
}

fn require_generation_below_frontier(
    generation: crate::contracts::indexes::data::definition::DerivedIndexGenerationId,
    frontier: u64,
) -> Result<(), DurabilityError> {
    if generation.0 == 0 || generation.0 >= frontier {
        return Err(DurabilityError::corrupt_checkpoint(
            "checkpoint index generation exceeds its eager identity frontier",
        ));
    }
    Ok(())
}

pub fn require_generation_affinity(
    generation: &crate::branch::indexes::data::DerivedIndexGeneration,
) -> Result<(), DurabilityError> {
    if generation.source_branch_id != generation.applicability.branch_id {
        return Err(DurabilityError::corrupt_checkpoint(
            "derived index generation branch affinity mismatches source",
        ));
    }
    Ok(())
}
