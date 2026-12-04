//! One move-only result retains every real member and intrinsic directory owner.
pub mod dictionary_pages;
pub mod lineage_pages;
use super::super::symbols::OriginalSymbolDictionary;
use super::{array_stop, encode_indexes, map_stop, OriginalCheckpointLineage};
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
        Option<RelationalDurableMemberLocator>,
    pub(in crate::internal_port::durability::authority::checkpoint_complete) members:
        ExecutionOrderedMap<RelationalDurableMemberLocator, RelationalCheckpointMember>,
}
pub(in crate::internal_port::durability::authority::checkpoint_complete) fn capture_metadata_members(
    dictionary: &OriginalSymbolDictionary<'_>,
    lineage: &OriginalCheckpointLineage<'_>,
    indexes: &OriginalCheckpointIndexes,
    managed: &[worth_relational_branch::internal_port::validation::candidate_source::image::checkpoint::ManagedIndexCheckpointArtifact],
    issued: &dyn Fn(
        &worth_relational_contracts::internal_port::history::data::coordinates::BranchId,
    ) -> bool,
    retained: &dyn Fn(&worth_relational_contracts::internal_port::indexes::data::basis_checkpoint::IndexBasisCheckpoint) -> bool,
    prior: Option<&RelationalCheckpointManifest>,
    request: &ExecutionRequest<'_, '_>,
) -> Result<CheckpointMetadataMembers, Denial> {
    let mut members = ExecutionOrderedMap::default();
    let (symbols, symbol_buckets) =
        dictionary_pages::capture(dictionary, prior, request, &mut members)?;
    let (nodes, events) = lineage_pages::capture(lineage, prior, request, &mut members)?;
    let derived_indexes = add(
        &mut members,
        encode_indexes(indexes, issued, retained, request).map_err(stop)?,
        request,
    )?;
    let managed_indexes = if managed.is_empty() {
        None
    } else {
        use crate::durability::log::native_checkpoint_codec::member_frame;
        use worth_relational_storage::internal_port::storage::data::member_frame::MemberKind;

        let encoded = member_frame::encode_for_request(MemberKind::DerivedIndex, &managed, request)?;
        Some(add(&mut members, encoded, request)?)
    };
    Ok(CheckpointMetadataMembers {
        symbols,
        symbol_buckets,
        lineage: nodes,
        lineage_events: events,
        derived_indexes,
        managed_indexes,
        members,
    })
}
fn add(
    members: &mut ExecutionOrderedMap<RelationalDurableMemberLocator, RelationalCheckpointMember>,
    (locator, bytes): (RelationalDurableMemberLocator, ExecutionImmutableBytes),
    request: &ExecutionRequest<'_, '_>,
) -> Result<RelationalDurableMemberLocator, Denial> {
    if members.get(&locator).is_none() {
        members
            .insert_cloned_native_for_request(
                &locator,
                &RelationalCheckpointMember::New { locator, bytes },
                *request,
            )
            .map_err(map_stop)?;
    }
    Ok(locator)
}
fn stop(cause: RelationalRecoveryStop) -> Denial {
    worth_relational_contracts::internal_port::durability::data::native_checkpoint_capture_denial::capture_stop(cause)
}
