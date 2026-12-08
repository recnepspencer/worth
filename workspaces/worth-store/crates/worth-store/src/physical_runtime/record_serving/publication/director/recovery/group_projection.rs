//! Adapts verified WAL members to the live prepared-root merger.

use crate::physical_runtime::cache::staging::OperationAllocationGrant;
use std::num::NonZeroU64;
use worth_proof::NonEmpty;
use worth_store_physical_format::{DurableFreeSpaceManifestHeader, DurablePhysicalRootManifest};

use super::{
    append, projection, staging_failure::arena as arena_failure, RecordPublicationDirector,
    StagingFailure,
};
use crate::physical_runtime::{
    durability::WalBoundPhysicalDataPlan,
    record_serving::planning::{
        merge_settled_root_projections, prepared_payload::PreparedRecordPayloadPlan,
    },
    recovery::replay_wal::{RedoMember, RedoPayload},
    AdmittedRecordPlacementPolicy, PhysicalMutationIdentity, RecoveryReplayReason as Replay,
    ServingPhysicalRuntime,
};

pub(super) struct RecoveredCompletion {
    pub(super) records: Box<[worth_store_physical_format::PersistedRecordIdentity]>,
    pub(super) frames: u32,
    pub(super) blob_drops: usize,
}

pub(super) struct RecoveredGroupProjection {
    pub(super) prepared: PreparedRecordPayloadPlan,
    pub(super) allocation_bytes: NonZeroU64,
    pub(super) rewrite_data: Option<WalBoundPhysicalDataPlan>,
    pub(super) completions: Vec<RecoveredCompletion>,
    pub(super) growth: Vec<PhysicalMutationIdentity>,
    pub(super) retain_history_root: bool,
    pub(super) retain_source_root: bool,
}

impl RecordPublicationDirector {
    pub(super) fn project_recovered_group(
        &self,
        serving: &ServingPhysicalRuntime,
        base: &DurablePhysicalRootManifest,
        placement: AdmittedRecordPlacementPolicy,
        group: &[RedoMember],
    ) -> Result<RecoveredGroupProjection, StagingFailure> {
        let mut rewrite_data = None;
        let mut projected = Vec::with_capacity(group.len());
        let mut completions = Vec::with_capacity(group.len());
        let mut growth = Vec::new();
        let mut retain_history_root = false;
        let mut retain_source_root = false;
        for member in group {
            let (projected_member, frames) = match &member.payload {
                RedoPayload::Projection { projection, drop } => {
                    if let worth_store_physical_format::PersistedPhysicalRecoveryPayload::SourceCopy(recipe) = projection.payload() {
                        retain_history_root = true;
                        // Reopen attributes the displaced extent to this transition's source.
                        retain_source_root = true;
                        self.admit_recovered_copy(member, projection, *recipe, base)
                            .map_err(|failure| append(Replay::CopySourceRequired, failure))?;
                    }
                    let mut prepared = projection::reconstruct(projection, base, placement)?;
                    self.project_recovered_release(
                        serving,
                        member,
                        projection,
                        drop.as_deref(),
                        &mut prepared,
                    )?;
                    (
                        prepared,
                        projection.frames().map_or(0, |frames| frames.len() as u32),
                    )
                }
                RedoPayload::Rewrite(redo) => {
                    retain_history_root = true;
                    let (projection, data) =
                        self.reconstruct_rewrite(member, *redo, base, placement)?;
                    let frames = data.frames().ok_or(Replay::RewriteBinding)?.len() as u32;
                    rewrite_data = Some(data);
                    (projection, frames)
                }
            };
            retain_history_root |= projected_member.release_head_effect.is_some();
            completions.push(RecoveredCompletion {
                records: projected_member.records.clone().into_boxed_slice(),
                frames,
                blob_drops: match &member.payload {
                    RedoPayload::Projection { drop: Some(_), .. } => {
                        projected_member.drop_records.len()
                    }
                    _ => 0,
                },
            });
            if !projected_member.drop_records.is_empty() {
                let allocation = self
                    .residency
                    .begin_foreground_write_operation(
                        projected_member.root_publication_allocation_bytes,
                    )
                    .map_err(StagingFailure::Residency)?;
                self.charge_recovered_drops(member, &projected_member, &allocation)?;
            }
            if !projected_member.drop_records.is_empty()
                || matches!(member.payload, RedoPayload::Rewrite(_))
            {
                growth.push(member.binding.mutation());
            }
            self.note_extent_births(&projected_member);
            projected.push(projected_member);
        }
        let projected = NonEmpty::try_from_vec(projected).map_err(|_| Replay::EmptyGroup)?;
        let (prepared, allocation_bytes) = merge_settled_root_projections(projected)
            .map_err(|(_, failure)| Replay::GroupProjection(failure.cause()))?
            .into_parts();
        Ok(RecoveredGroupProjection {
            prepared,
            allocation_bytes,
            rewrite_data,
            completions,
            growth,
            retain_history_root,
            retain_source_root,
        })
    }

    pub(super) fn restore_recovered_arena_reservations(
        &self,
        allocation: &OperationAllocationGrant,
        placement: AdmittedRecordPlacementPolicy,
        current_free_space: &DurableFreeSpaceManifestHeader,
        prepared: &mut PreparedRecordPayloadPlan,
    ) -> Result<(), StagingFailure> {
        if prepared.arena_reservations.is_empty()
            && prepared.placements.values().any(|placement| {
                matches!(
                    placement,
                    worth_store_physical_format::CurrentPhysicalRecordPlacement::Extent(_)
                )
            })
        {
            let arena = self
                .arena_allocation_owner(allocation, placement, current_free_space)
                .map_err(|failure| append(Replay::ArenaReservation, failure))?;
            for placed in prepared.placements.values() {
                if let worth_store_physical_format::CurrentPhysicalRecordPlacement::Extent(placed) =
                    placed
                {
                    prepared.arena_reservations.push(
                        crate::physical_runtime::record_serving::arena::ArenaReservation::restore(
                            &arena,
                            placed.arena_range(),
                        )
                        .map_err(arena_failure)?,
                    );
                }
            }
        }
        Ok(())
    }
}
