use super::super::super::root_state::RootStateOwner;
use super::super::super::{selected_segment_rewrite::damaged, RecordPublicationDirector};
use super::super::extent_record_rewrite::current_extent_source;
use super::{
    advance::{CopyProducer, ExtentCopySession, PhysicalExtentCopyPhase},
    PhysicalExtentCopyProgress,
};
use crate::physical_runtime::record_serving::access::extent_rewrite_source::{
    open_extent_rewrite_source, ExtentRewriteCursor, ExtentRewriteSourceRequest,
};
use crate::physical_runtime::record_serving::{
    arena::{ArenaEvacuationLease, ArenaReservation},
    RecordAppendDenial, RecordAppendError,
};
use crate::physical_runtime::{
    AdmittedRecordPlacementPolicy, PhysicalMutationPreparationOutcome,
    PhysicalMutationPreparationSuccess, PhysicalMutationRequest,
};
use sha2::{Digest, Sha256};
use worth_proof::TransitionOutcome;
use worth_store_physical_format::{
    arena_tier_at_epoch, DurableExtentRecordPlacement, PhysicalTierClass,
};

impl RecordPublicationDirector {
    pub(in super::super::super) fn begin_extent_copy(
        &self,
        placement: AdmittedRecordPlacementPolicy,
        request: PhysicalMutationRequest,
        selected: DurableExtentRecordPlacement,
        producer: CopyProducer,
    ) -> Result<
        Result<PhysicalExtentCopyProgress, PhysicalMutationPreparationOutcome>,
        RecordAppendError,
    > {
        self.begin_extent_copy_to_tier(
            placement,
            request,
            selected,
            selected.tier_class(),
            producer,
        )
    }

    fn begin_extent_copy_to_tier(
        &self,
        placement: AdmittedRecordPlacementPolicy,
        request: PhysicalMutationRequest,
        selected: DurableExtentRecordPlacement,
        target_tier: PhysicalTierClass,
        producer: CopyProducer,
    ) -> Result<
        Result<PhysicalExtentCopyProgress, PhysicalMutationPreparationOutcome>,
        RecordAppendError,
    > {
        let roots = &self.roots;
        // The copy's intent names its source root, reads its source extent
        // from media and stacks its publication on that root: it starts only
        // from a materialized root. WAL-first commits are fenced and the
        // committed chain published, then the root on media is captured.
        let install_fence = self
            .fence_and_publish_committed_chain()
            .map_err(|_| RecordAppendError::Denied(RecordAppendDenial::PhysicalPressure))?;
        let mut slot = self.compaction.lock_copy_session();
        if slot.is_some() {
            return Err(RecordAppendError::Denied(
                RecordAppendDenial::PhysicalPressure,
            ));
        }
        let mut obligation_slot = self.compaction.lock_copy_obligation();
        if obligation_slot.is_some() {
            return Err(RecordAppendError::Denied(
                RecordAppendDenial::PhysicalPressure,
            ));
        }
        let operation = request.idempotency_key().identity().bytes();
        let allocation = self.copy_allocation()?;
        let (materialized, lease) = roots
            .root_owner
            .capture_materialized_root(&install_fence)
            .map_err(|_| damaged())?;
        let root = crate::physical_runtime::durability::plan_extent_copy(&materialized);
        if current_extent_source(roots, root.manifest(), selected.record())? != selected {
            return Err(damaged());
        }
        let cursor = copy_source_cursor(roots, selected, &allocation)?;
        let (current, free) = roots.root_owner.snapshot();
        drop(install_fence);
        if arena_tier_at_epoch(free.tier_epoch_start(), selected.arena_range().arena())
            != selected.tier_class()
        {
            return Err(damaged());
        }
        if target_tier != selected.tier_class()
            && (root.manifest().tier_epoch_anchor().is_none()
                || free.tier_epoch_start().is_none()
                || current.root_cell() != root.manifest().root_cell()
                || free.generation() != root.generation()
                || free.tree_identity() != root.manifest().tree_identity())
        {
            return Err(RecordAppendError::Denied(
                RecordAppendDenial::BlobMovementUnsupportedTier,
            ));
        }
        let owner = roots.arena_allocation_owner(&allocation, placement, &free)?;
        let reservation =
            ArenaReservation::reserve_in_tier(&owner, selected.arena_range().length(), target_tier)
                .map_err(|_| RecordAppendError::Denied(RecordAppendDenial::PhysicalPressure))?;
        if reservation.range().arena() == selected.arena_range().arena() {
            return Err(damaged());
        }
        let growth = roots
            .root_owner
            .publication_admission()
            .reserve_retained_bytes(reservation.range().length())
            .map_err(|_| RecordAppendError::Denied(RecordAppendDenial::RetentionPressure))?;
        let prepared = match self
            .prepare_extent_copy_request(placement, request, selected.record())
            .into_raw()
        {
            TransitionOutcome::Success(PhysicalMutationPreparationSuccess::Prepared(prepared)) => {
                prepared
            }
            other => return Ok(Err(other.into())),
        };
        if prepared.extent_rewrite_source() != Some(selected) {
            return Err(damaged());
        }
        let binding =
            crate::physical_runtime::durability::PhysicalMutationUnresolvedBindingObservation::new(
                prepared.idempotency_identity(),
                prepared.request_fingerprint(),
                prepared.mutation_identity(),
            );
        *obligation_slot = Some(std::sync::Arc::new(std::sync::Mutex::new(
            super::obligation::CopyObligation {
                operation,
                source_lease: lease,
                reservation: std::sync::Arc::new(std::sync::Mutex::new(
                    super::obligation::CopyDestination::Reserved(reservation.retain_obligation()),
                )),
                physical_growth: Some(growth),
                binding: super::obligation::CopyBinding::Live(binding),
                intent: None,
                carrier_alive: false,
                publication_lsn: None,
                resolved: false,
                published_root: None,
                resolution: None,
                inspection: false,
                drained: false,
                resolution_requested: None,
            },
        )));
        let session = ExtentCopySession {
            producer,
            prepared: prepared.mark_extent_copy(root.generation(), selected),
            source: selected,
            target_tier,
            reservation,
            allocation,
            cursor,
            digest: Sha256::new(),
            completed: 0,
            intent: None,
            durable: None,
            writes: None,
            next_ordinal: 1,
            pending: None,
            synchronization: None,
            verified_membership: None,
            intent_escaped: false,
            phase: PhysicalExtentCopyPhase::Hashing,
        };
        let progress = session.progress();
        *slot = Some(session);
        Ok(Ok(progress))
    }
}

impl super::super::super::PhysicalRecordSubmission {
    /// Admission is reachable only with a Store-authenticated blob tree edge
    /// and its retained protected read. A bare RecordId cannot start movement.
    pub(in crate::physical_runtime) fn begin_selected_blob_chunk_copy(
        &self,
        hold: &crate::physical_runtime::BlobMovementReadHold<'_>,
        placement: AdmittedRecordPlacementPolicy,
        request: PhysicalMutationRequest,
    ) -> Result<
        Result<PhysicalExtentCopyProgress, PhysicalMutationPreparationOutcome>,
        RecordAppendError,
    > {
        self.begin_selected_blob_chunk_copy_inner(hold, placement, request, None)
    }

    /// Store-only tier target. No caller-facing target authority is exposed
    /// until C8 has installed a verified epoch/custody basis on reopen.
    pub(in crate::physical_runtime) fn begin_selected_blob_chunk_copy_in_tier(
        &self,
        hold: &crate::physical_runtime::BlobMovementReadHold<'_>,
        placement: AdmittedRecordPlacementPolicy,
        request: PhysicalMutationRequest,
        target_tier: PhysicalTierClass,
    ) -> Result<
        Result<PhysicalExtentCopyProgress, PhysicalMutationPreparationOutcome>,
        RecordAppendError,
    > {
        self.begin_selected_blob_chunk_copy_inner(hold, placement, request, Some(target_tier))
    }

    fn begin_selected_blob_chunk_copy_inner(
        &self,
        hold: &crate::physical_runtime::BlobMovementReadHold<'_>,
        placement: AdmittedRecordPlacementPolicy,
        request: PhysicalMutationRequest,
        target_tier: Option<PhysicalTierClass>,
    ) -> Result<
        Result<PhysicalExtentCopyProgress, PhysicalMutationPreparationOutcome>,
        RecordAppendError,
    > {
        let director = self.director.upgrade().ok_or_else(damaged)?;
        if !placement.admits(director.roots.format) {
            return Err(RecordAppendError::Denied(
                RecordAppendDenial::PlacementFormatMismatch,
            ));
        }
        let (root, _) = director.roots.root_owner.snapshot();
        if root.generation() != hold.selected_root_generation() {
            return Err(RecordAppendError::Denied(
                RecordAppendDenial::RewriteSpanNotLive,
            ));
        }
        let selected = director.current_extent_source(&root, hold.selected_record())?;
        if selected.content_class()
            != worth_store_physical_format::SelectedRecordContentClass::Blob(
                worth_store_physical_format::BlobRecordKind::Chunk,
            )
        {
            return Err(RecordAppendError::Denied(
                RecordAppendDenial::BlobMovementSourceClassMismatch,
            ));
        }
        if target_tier.is_none() && selected.tier_class() != PhysicalTierClass::Primary {
            return Err(RecordAppendError::Denied(
                RecordAppendDenial::BlobMovementUnsupportedTier,
            ));
        }
        let target_tier = target_tier.unwrap_or(selected.tier_class());
        // Keep the source arena out of destination selection. Once begin has
        // reserved a distinct range, the copy's own root lease and reservation
        // retain both sides for its full lifecycle.
        let allocation = director.copy_allocation()?;
        let (selected_root, free) = director.roots.root_owner.snapshot();
        if (selected.tier_class() != PhysicalTierClass::Primary
            || target_tier != PhysicalTierClass::Primary)
            && (selected_root.tier_epoch_anchor().is_none()
                || free.tier_epoch_start().is_none()
                || selected_root.root_cell() != root.root_cell())
        {
            return Err(RecordAppendError::Denied(
                RecordAppendDenial::BlobMovementUnsupportedTier,
            ));
        }
        let owner = director
            .roots
            .arena_allocation_owner(&allocation, placement, &free)?;
        let _exclusion = ArenaEvacuationLease::acquire(&owner, selected.arena_range().arena())
            .map_err(|_| RecordAppendError::Denied(RecordAppendDenial::PhysicalPressure))?;
        director.begin_extent_copy_to_tier(
            placement,
            request,
            selected,
            target_tier,
            CopyProducer::BlobMovement,
        )
    }
}

impl RecordPublicationDirector {
    pub(in super::super::super) fn copy_allocation(
        &self,
    ) -> Result<
        crate::physical_runtime::cache::staging::ForegroundWriteAllocationGrant,
        RecordAppendError,
    > {
        // Source residency plus destination encoding and one fixed manifest.
        let bytes = u64::from(self.roots.format.declaration().page_size().bytes())
            .checked_mul(3)
            .and_then(std::num::NonZeroU64::new)
            .ok_or_else(damaged)?;
        self.roots
            .residency
            .begin_foreground_write_operation(bytes)
            .map_err(|denial| RecordAppendError::Denied(RecordAppendDenial::from_residency(denial)))
    }
}

pub(super) fn copy_source_cursor(
    roots: &RootStateOwner,
    source: DurableExtentRecordPlacement,
    allocation: &crate::physical_runtime::cache::staging::OperationAllocationGrant,
) -> Result<ExtentRewriteCursor, RecordAppendError> {
    open_extent_rewrite_source(
        ExtentRewriteSourceRequest {
            residency: roots.residency.clone(),
            store: roots.durability.store_identity(),
            format: roots.format,
            generation: roots.generation,
            allocation,
        },
        source,
    )
    .map_err(|_| damaged())
}
