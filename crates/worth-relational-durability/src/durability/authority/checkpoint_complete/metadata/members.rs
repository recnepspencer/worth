//! One move-only result retains every real member and intrinsic directory owner.
pub mod dictionary_pages;
pub mod lineage_pages;
use super::super::permanent_members::PermanentMembers;
use super::super::symbols::OriginalSymbolDictionary;
use super::{array_stop, encode_indexes, OriginalCheckpointLineage};
use crate::durability::data::*;
use worth_relational_storage::internal_port::durability::medium::cold_source::RelationalDurableMemberLocator;
use worth_relational_indexes::internal_port::runtime::state::subsystems::indexing::checkpoint_inputs::OriginalCheckpointIndexes;
use worth_execution::{ExecutionImmutableBytes, ExecutionOrderedMap, ExecutionRequest};
use RelationalNativeCheckpointCaptureDenial as Denial;
pub(in crate::internal_port::durability::authority::checkpoint_complete) struct CheckpointMetadataMembers
{
    pub(in crate::internal_port::durability::authority::checkpoint_complete) symbols:
        CheckpointPages,
    pub(in crate::internal_port::durability::authority::checkpoint_complete) symbol_buckets:
        CheckpointSymbolBuckets,
    pub(in crate::internal_port::durability::authority::checkpoint_complete) lineage:
        CheckpointPages,
    pub(in crate::internal_port::durability::authority::checkpoint_complete) lineage_events:
        CheckpointLineageEventPages,
    pub(in crate::internal_port::durability::authority::checkpoint_complete) derived_indexes:
        RelationalDurableMemberLocator,
    pub(in crate::internal_port::durability::authority::checkpoint_complete) managed_indexes:
        Vec<RelationalManagedIndexCheckpointEntry>,
    pub(in crate::internal_port::durability::authority::checkpoint_complete) members:
        ExecutionOrderedMap<RelationalDurableMemberLocator, RelationalCheckpointMember>,
}
pub(in crate::internal_port::durability::authority::checkpoint_complete) fn capture_metadata_members(
    dictionary: &OriginalSymbolDictionary<'_>,
    lineage: &OriginalCheckpointLineage<'_>,
    indexes: &OriginalCheckpointIndexes,
    issued: &dyn Fn(
        &worth_relational_contracts::internal_port::history::data::coordinates::BranchId,
    ) -> bool,
    retained: &dyn Fn(&worth_relational_contracts::internal_port::indexes::data::basis_checkpoint::IndexBasisCheckpoint) -> bool,
    prior: Option<&RelationalCheckpointManifest>,
    placement: &mut RelationalCheckpointMemberPlacement<'_>,
    request: &ExecutionRequest<'_, '_>,
) -> Result<CheckpointMetadataMembers, Denial> {
    let mut members = ExecutionOrderedMap::default();
    let mut capture = PermanentMembers::new(&mut members, placement, *request);
    let (symbols, symbol_buckets) =
        dictionary_pages::capture(dictionary, prior, request, &mut capture)?;
    let (nodes, events) = lineage_pages::capture(lineage, prior, request, &mut capture)?;
    let derived_indexes = add(
        &mut capture,
        encode_indexes(indexes, issued, retained, request).map_err(stop)?,
    )?;
    Ok(CheckpointMetadataMembers {
        symbols,
        symbol_buckets,
        lineage: nodes,
        lineage_events: events,
        derived_indexes,
        managed_indexes: Vec::new(),
        members,
    })
}
fn add(
    members: &mut PermanentMembers<'_, '_, '_, '_>,
    (locator, bytes): (RelationalDurableMemberLocator, ExecutionImmutableBytes),
) -> Result<RelationalDurableMemberLocator, Denial> {
    members.emit(locator, bytes)?;
    Ok(locator)
}
fn stop(cause: RelationalRecoveryStop) -> Denial {
    worth_relational_contracts::internal_port::durability::data::native_checkpoint_capture_denial::capture_stop(cause)
}
