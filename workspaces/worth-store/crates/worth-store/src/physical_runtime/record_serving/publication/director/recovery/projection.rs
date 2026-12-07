use std::num::NonZeroU64;

use worth_store_physical_format::{
    DerivedFamilyRootDirectoryBinding, DurablePhysicalRootManifest, IndexedThroughBlobPublication,
    PersistedPhysicalRecoveryOperation, SegmentPageKey,
};

use crate::physical_runtime::{
    record_serving::planning::{
        inline_segment_plan::InlineSegmentAllocation,
        prepared_root_projection::RecordAnchorAdvanceSet, PreparedPhysicalRootProjection,
    },
    recovery::replay_wal::RedoMember,
    AdmittedRecordPlacementPolicy, PhysicalManifestCapacityTransition,
};

/// Rebuilds the live planner's input from the exact geometry already bound
/// by the durable WAL member. The live projection merger checks the group's
/// overlap rules before any successor is staged.
pub(super) fn reconstruct(
    member: &RedoMember,
    base: &DurablePhysicalRootManifest,
    placement: AdmittedRecordPlacementPolicy,
) -> Result<PreparedPhysicalRootProjection, &'static str> {
    use PersistedPhysicalRecoveryOperation as Operation;
    let projection = &member.projection;
    let state = projection.root_state();
    if projection.source_root_generation() != base.generation()
        || state.successor_manifest_capacity() != placement.manifest_capacity().get()
    {
        return Err("WAL member disagrees with the replay root");
    }
    let transition = match state.manifest_capacity_transition() {
        1 => PhysicalManifestCapacityTransition::PreserveCurrent,
        2 => PhysicalManifestCapacityTransition::ReconstructToRequested,
        _ => return Err("unknown WAL manifest capacity transition"),
    };
    let records = projection.record_identities().to_vec();
    let placements = projection
        .placements()
        .iter()
        .copied()
        .map(|placement| (placement.record(), placement))
        .collect();
    let mut prepared = PreparedPhysicalRootProjection {
        derived_updates: Default::default(),
        release_head_effect: None,
        arena_reservations: Vec::new(),
        root_publication_allocation_bytes: NonZeroU64::new(
            state.root_publication_allocation_bytes(),
        )
        .ok_or("empty replay root allocation budget")?,
        source_root: base.clone(),
        blob_reuse_source_fence: matches!(projection.operation(), Operation::ChunkReused(_)),
        manifest_capacity_transition: transition,
        placement,
        inserted_records: records.len() as u64,
        records,
        drop_records: Default::default(),
        payload_manifests: projection
            .manifests()
            .iter()
            .map(|manifest| (manifest.coordinate(), manifest.bytes().to_vec()))
            .collect(),
        placements,
        retired_inline_witnesses: Default::default(),
        segment_updates: projection
            .segment_updates()
            .iter()
            .copied()
            .map(|update| (SegmentPageKey::from(update), update))
            .collect(),
        segment_removals: projection.segment_removals().iter().copied().collect(),
        inline_allocations: state
            .inline_allocations()
            .iter()
            .copied()
            .map(InlineSegmentAllocation::from_persisted)
            .collect(),
        last_inline_record: state.last_inline_record(),
        last_inline_segment: state.last_inline_segment(),
        observation: Default::default(),
        requires_maintenance_protocol: base.requires_maintenance_protocol(),
    };
    apply_operation(&mut prepared, projection.operation())?;
    Ok(prepared)
}

fn apply_operation(
    prepared: &mut PreparedPhysicalRootProjection,
    operation: &PersistedPhysicalRecoveryOperation,
) -> Result<(), &'static str> {
    use PersistedPhysicalRecoveryOperation as Operation;
    match operation {
        Operation::GenerationPublished(binding) => {
            prepared.set_latest_blob_publication(
                IndexedThroughBlobPublication::new(
                    binding.candidate_root_generation(),
                    binding.record(),
                    binding.record_payload_sha256(),
                )
                .ok_or("empty blob publication generation")?,
            );
        }
        Operation::DedupeQuarantined(binding) => {
            prepared.set_latest_blob_quarantine(binding.record());
        }
        Operation::DerivedDirectory {
            binding,
            retirement,
        } => {
            let expected = retirement
                .as_ref()
                .and_then(|retirement| retirement.expected_previous());
            prepared.set_derived_directory(
                DerivedFamilyRootDirectoryBinding::new(
                    binding.record().record(),
                    binding.indexed_through(),
                ),
                expected,
                binding.indexed_through_quarantine().flatten(),
                operation.retired_records(),
            );
        }
        Operation::RecordAnchorsAdvanced(advance) => {
            prepared.set_record_anchor_advances(
                RecordAnchorAdvanceSet::new(advance.advances())
                    .ok_or("invalid recovered record anchor advance roster")?,
            );
            prepared.release_anchored_records(advance.released());
        }
        Operation::RecordsDropped { .. } | Operation::TerminalReleaseHeadRetired(_) => {
            return Err("release custody is required to replay this WAL member");
        }
        Operation::None
        | Operation::SessionDeclared(_)
        | Operation::SessionFrontier(_)
        | Operation::SessionAbandoned(_)
        | Operation::ChunkReused(_)
        | Operation::SealedPagesVacated => {}
    }
    Ok(())
}
