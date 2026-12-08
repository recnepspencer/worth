use super::super::super::{selected_segment_rewrite::damaged, RecordPublicationDirector};
use super::super::extent_record_rewrite::{current_extent_source, ExtentReplacement};
use super::{obligation::CopyCapabilityHold, ExtentCopySynchronization, ExtentCopyWriteEvidence};
use crate::physical_runtime::durability::DurableMaintenanceReceipt;
use crate::physical_runtime::durability::{PreparedPhysicalDataPlan, RetiredArtifact};
use crate::physical_runtime::record_serving::arena::ArenaReservation;
use crate::physical_runtime::record_serving::planning::free_space_routing::free_space_repack_bytes;
use crate::physical_runtime::record_serving::{PreparedPhysicalRootProjection, RecordAppendError};
use crate::physical_runtime::PreparedPhysicalMutation;
use std::num::NonZeroU64;
use worth_store_physical_format::PhysicalExtentCopyIntent;

impl RecordPublicationDirector {
    /// Called only after the normal publication owner has acquired its short
    /// exclusive pending scope. The copy's original root is not rebased redo.
    pub(in super::super::super) fn build_extent_copy_adoption(
        &self,
        prepared: &mut PreparedPhysicalMutation,
        copy: CompletedExtentCopy,
    ) -> Result<
        (PreparedPhysicalDataPlan, PreparedPhysicalRootProjection),
        (CompletedExtentCopy, RecordAppendError),
    > {
        let (root, free_space) = self.roots.root_owner.snapshot();
        let intent = copy.intent();
        let current = match current_extent_source(&self.roots, &root, intent.source().record()) {
            Ok(current) => current,
            Err(error) => return Err((copy, error)),
        };
        if prepared.extent_copy_source() != Some(intent.source())
            || prepared.idempotency_identity().bytes() != intent.operation()
            || copy
                .validate_adoption(current, prepared.mutation_identity().runtime_identity())
                .is_err()
        {
            return Err((copy, damaged()));
        }
        let page_bytes = u64::from(self.roots.format.declaration().page_size().bytes());
        // One reservation can split a free range and expose a new arena
        // tail. Charge the repack bound for the current frontier before WAL.
        let new_arenas = intent
            .destination()
            .arena_range()
            .arena()
            .get()
            .saturating_add(1)
            .saturating_sub(free_space.next_arena());
        let Some(allocation_bytes) = free_space_repack_bytes(
            &free_space,
            prepared.placement().manifest_capacity().get(),
            page_bytes,
            new_arenas.saturating_add(1),
        )
        .and_then(|bytes| bytes.checked_add(page_bytes * 3))
        .and_then(NonZeroU64::new) else {
            return Err((copy, damaged()));
        };
        let CompletedExtentCopy { proof, reservation } = copy;
        self.roots.root_owner.note_displaced(
            prepared.mutation_identity(),
            root.generation(),
            RetiredArtifact::Extent {
                extent: current.extent().get(),
                generation: current.extent_generation(),
                range: current.arena_range(),
            },
            current.arena_range().length(),
        );
        prepared.rebase_extent_copy_root(root.generation());
        let projection = ExtentReplacement {
            source_root: root,
            placement: prepared.placement(),
            capacity_transition: prepared.manifest_capacity_transition(),
            reservation,
            allocation_bytes,
            destination: intent.destination(),
            copies: u64::from(intent.chunk_count()),
            page_bytes,
            // The settled copy already wrote and synchronized the exact manifest.
            payload_manifest: None,
        }
        .project();
        Ok((PreparedPhysicalDataPlan::SourceCopy(proof), projection))
    }
}

impl super::super::super::PhysicalRecordSubmission {
    /// Takes the completed bounded copy into the ordinary mutation pipeline.
    /// The latest root is captured only when this prepared mutation executes.
    pub fn prepare_completed_extent_copy(
        &self,
    ) -> Result<PreparedPhysicalMutation, crate::physical_runtime::RecordAppendDenial> {
        let director = self
            .director
            .upgrade()
            .ok_or(crate::physical_runtime::RecordAppendDenial::PublicationAuthorityReleased)?;
        let (prepared, copy) =
            director
                .compaction
                .take_completed_extent_copy()
                .map_err(|error| match error {
                    RecordAppendError::Denied(denial) => denial,
                    _ => crate::physical_runtime::RecordAppendDenial::PublishedLayoutDamaged,
                })?;
        Ok(prepared.attach_completed_extent_copy(copy))
    }
}

/// The verified copy and its still-unpublished destination reservation.
pub(in crate::physical_runtime) struct CompletedExtentCopy {
    // Dropping an unused carrier releases its reservation before allowing cancellation.
    pub(super) reservation: ArenaReservation,
    pub(super) proof: AdoptedExtentCopy,
}

impl CompletedExtentCopy {
    pub(in crate::physical_runtime) const fn intent(&self) -> PhysicalExtentCopyIntent {
        self.proof.intent()
    }

    fn validate_adoption(
        &self,
        current: worth_store_physical_format::DurableExtentRecordPlacement,
        runtime: crate::physical_runtime::RuntimeIdentity,
    ) -> Result<(), ()> {
        self.proof.obligation.require_live()?;
        if current != self.proof.intent.source()
            || self.proof.writes.last_work().runtime() != runtime
            || self.reservation.range() != self.proof.intent.destination().arena_range()
            || !self
                .proof
                .synchronization
                .matches_writes(&self.proof.writes)
            || !self.reservation.is_live()
        {
            return Err(());
        }
        Ok(())
    }
}

/// Settled-copy authority retained through final WAL and root publication.
/// The obligation holds the source lease. The destination reservation travels
/// separately in the root projection.
pub(in crate::physical_runtime) struct AdoptedExtentCopy {
    pub(super) intent: PhysicalExtentCopyIntent,
    pub(super) durable: DurableMaintenanceReceipt,
    pub(super) writes: ExtentCopyWriteEvidence,
    pub(super) synchronization: ExtentCopySynchronization,
    pub(super) obligation: CopyCapabilityHold,
}

impl AdoptedExtentCopy {
    pub(in crate::physical_runtime) const fn intent(&self) -> PhysicalExtentCopyIntent {
        self.intent
    }
    pub(in crate::physical_runtime) fn durable_intent_lsn(&self) -> u64 {
        self.durable.interval().2
    }
    pub(in crate::physical_runtime) fn intent_digest(&self) -> [u8; 32] {
        self.durable.payload_digest()
    }
    pub(in crate::physical_runtime) fn writes(&self) -> &ExtentCopyWriteEvidence {
        &self.writes
    }
    pub(in crate::physical_runtime) fn synchronization(&self) -> &ExtentCopySynchronization {
        &self.synchronization
    }
    pub(in crate::physical_runtime) fn require_live_source(&self) -> Result<(), ()> {
        self.obligation.require_live()
    }
    pub(in crate::physical_runtime) fn bind_publication(&self, lsn: u64) -> Result<(), ()> {
        self.obligation.bind_publication(lsn)
    }
    pub(in crate::physical_runtime) fn release_publication_before_effect(
        &self,
        lsn: u64,
    ) -> Result<(), ()> {
        self.obligation.release_publication_before_effect(lsn)
    }
}
