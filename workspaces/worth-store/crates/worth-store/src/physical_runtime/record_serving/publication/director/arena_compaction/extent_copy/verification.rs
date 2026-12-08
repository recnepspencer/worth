use super::super::super::{selected_segment_rewrite::damaged, RecordPublicationDirector};
use super::super::extent_record_rewrite::current_extent_source;
use super::obligation::CopyDestination;
use crate::physical_runtime::{durability::RetiredArtifact, recovery::replay_wal::RedoMember};
use worth_store_physical_format::{
    DurablePhysicalRootManifest, PersistedExtentCopyRecipe, PersistedPhysicalRecoveryProjection,
};

use super::advance::{ExtentCopySession, PhysicalExtentCopyPhase};
use crate::physical_runtime::record_serving::{
    CanonicalRecordReadFailure, RecordAppendDenial, RecordAppendError,
};
use sha2::Digest;
use worth_store_physical_format::integrity::{
    validate_extent_arena_frame, ExtentArenaFrameExpectation, ExtentArenaFrameIntegrityValidation,
    IntegrityValidatedExtentMembership, PhysicalArtifactScope, PhysicalByteRange,
    UntrustedPhysicalArtifact,
};
use worth_store_physical_format::{
    ExtentArenaFrameLayout, ExtentChunkFrame, PhysicalPageLsn, RecordArtifactFile,
    RecordFrameCoordinate,
};

#[derive(Clone, Copy)]
struct CopyChunkVerification {
    ordinal: u32,
    completed: u64,
    membership: IntegrityValidatedExtentMembership,
    intent_lsn: u64,
}

use super::super::super::root_state::RootStateOwner;
use super::super::ArenaCompactionOwner;

impl ArenaCompactionOwner {
    /// Acquires one synchronized destination frame through scheduled physical
    /// work, then validates its exact C9 arena scope before publication.
    pub(super) fn verify_copy_quantum(
        &self,
        roots: &RootStateOwner,
        copy: &mut ExtentCopySession,
    ) -> Result<(), RecordAppendError> {
        let intent = copy.intent.ok_or_else(damaged)?;
        if copy.next_ordinal == 0 {
            copy.verified_membership = Some(self.verify_destination_manifest(roots, intent)?);
            copy.next_ordinal = 1;
            return Ok(());
        }
        if copy.next_ordinal > intent.chunk_count() {
            let digest: [u8; 32] = copy.digest.clone().finalize().into();
            if digest != intent.source_digest() || copy.completed != intent.source().payload_bytes()
            {
                return Err(damaged());
            }
            copy.phase = PhysicalExtentCopyPhase::ReadyForAdoption;
            return Ok(());
        }
        let cursor = CopyChunkVerification {
            ordinal: copy.next_ordinal,
            completed: copy.completed,
            membership: copy.verified_membership.ok_or_else(damaged)?,
            intent_lsn: copy.durable.as_ref().ok_or_else(damaged)?.interval().2,
        };
        copy.completed += self.verify_destination_chunk(roots, intent, cursor, &mut copy.digest)?;
        copy.next_ordinal += 1;
        Ok(())
    }

    pub(in super::super::super) fn verify_recovered_copy_destination(
        &self,
        roots: &RootStateOwner,
        recipe: worth_store_physical_format::PersistedExtentCopyRecipe,
    ) -> Result<(), RecordAppendError> {
        let intent = recipe.intent();
        let mut cursor = CopyChunkVerification {
            ordinal: 1,
            completed: 0,
            membership: self.verify_destination_manifest(roots, intent)?,
            intent_lsn: recipe.intent_lsn(),
        };
        let mut digest = sha2::Sha256::new();
        for ordinal in 1..=intent.chunk_count() {
            cursor.ordinal = ordinal;
            cursor.completed +=
                self.verify_destination_chunk(roots, intent, cursor, &mut digest)?;
        }
        let observed: [u8; 32] = digest.finalize().into();
        if cursor.completed != intent.source().payload_bytes() || observed != intent.source_digest()
        {
            return Err(damaged());
        }
        Ok(())
    }

    fn verify_destination_manifest(
        &self,
        roots: &RootStateOwner,
        intent: worth_store_physical_format::PhysicalExtentCopyIntent,
    ) -> Result<IntegrityValidatedExtentMembership, RecordAppendError> {
        let manifest = intent
            .destination_manifest(roots.format.declaration())
            .ok_or_else(damaged)?;
        let range = intent.destination().arena_range();
        let artifact = RecordArtifactFile::ExtentArena {
            arena: range.arena().get(),
        };
        let expected = manifest.encode(roots.format.declaration());
        let coordinate =
            RecordFrameCoordinate::new(artifact, range.offset(), expected.len() as u32)
                .ok_or_else(damaged)?;
        let scope_range =
            PhysicalByteRange::new(range.offset(), expected.len() as u64).map_err(|_| damaged())?;
        let (observed, failure) = self.read_copy_frame_fresh(roots, coordinate)?;
        let input = UntrustedPhysicalArtifact::from_bounded_bytes(&observed);
        let scope = PhysicalArtifactScope::extent_manifest(
            roots.durability.store_identity(),
            roots.format.declaration(),
            intent.destination(),
            scope_range,
        );
        match validate_extent_arena_frame(input, ExtentArenaFrameExpectation::Manifest(scope)).0 {
            ExtentArenaFrameIntegrityValidation::Manifest(validated)
                if observed.as_ref() == expected =>
            {
                Ok(validated.membership())
            }
            _ => {
                failure.consume();
                Err(damaged())
            }
        }
    }

    fn verify_destination_chunk(
        &self,
        roots: &RootStateOwner,
        intent: worth_store_physical_format::PhysicalExtentCopyIntent,
        cursor: CopyChunkVerification,
        digest: &mut sha2::Sha256,
    ) -> Result<u64, RecordAppendError> {
        let CopyChunkVerification {
            ordinal,
            completed,
            membership,
            intent_lsn,
        } = cursor;
        let manifest = intent
            .destination_manifest(roots.format.declaration())
            .ok_or_else(damaged)?;
        let range = intent.destination().arena_range();
        let artifact = RecordArtifactFile::ExtentArena {
            arena: range.arena().get(),
        };
        let layout = ExtentArenaFrameLayout::new(roots.format.declaration(), intent.alignment())
            .ok_or_else(damaged)?;
        let chunk = ExtentChunkFrame::of(manifest, layout, ordinal)
            .filter(|chunk| chunk.coordinate().logical_offset() == completed)
            .ok_or_else(damaged)?;
        let expected_payload = chunk.payload_bytes() as usize;
        let offset = range
            .offset()
            .checked_add(chunk.offset())
            .ok_or_else(damaged)?;
        let frame =
            RecordFrameCoordinate::new(artifact, offset, chunk.length()).ok_or_else(damaged)?;
        let scope_range =
            PhysicalByteRange::new(offset, u64::from(chunk.length())).map_err(|_| damaged())?;
        let coordinate = chunk.coordinate();
        let scope = PhysicalArtifactScope::extent_chunk(
            roots.durability.store_identity(),
            roots.format.declaration(),
            coordinate,
            scope_range,
            range,
        );
        let (observed, failure) = self.read_copy_frame_fresh(roots, frame)?;
        let input = UntrustedPhysicalArtifact::from_bounded_bytes(&observed);
        let validated = match validate_extent_arena_frame(
            input,
            ExtentArenaFrameExpectation::Chunk { scope, membership },
        )
        .0
        {
            ExtentArenaFrameIntegrityValidation::Chunk(validated) => validated,
            _ => {
                failure.consume();
                return Err(damaged());
            }
        };
        let projection = match validated.project_chunk(input, coordinate) {
            Ok(projection) => projection,
            Err(_) => {
                failure.consume();
                return Err(damaged());
            }
        };
        let payload = match observed.get(projection.payload_range()) {
            Some(payload) => payload,
            None => {
                failure.consume();
                return Err(damaged());
            }
        };
        if payload.len() != expected_payload
            || projection.page_lsn() != PhysicalPageLsn::new(intent_lsn)
        {
            failure.consume();
            return Err(damaged());
        }
        digest.update(payload);
        Ok(payload.len() as u64)
    }

    fn read_copy_frame_fresh(
        &self,
        roots: &RootStateOwner,
        coordinate: RecordFrameCoordinate,
    ) -> Result<
        (
            Box<[u8]>,
            crate::physical_runtime::instance::PhysicalProjectionFailureCapability,
        ),
        RecordAppendError,
    > {
        roots
            .residency
            .read_fresh_exact(coordinate)
            .map_err(|failure| match failure.failure() {
                CanonicalRecordReadFailure::Backend(_)
                | CanonicalRecordReadFailure::Terminal(_)
                | CanonicalRecordReadFailure::SettlementMismatch => damaged(),
                _ => RecordAppendError::Denied(RecordAppendDenial::PhysicalPressure),
            })
    }
}

impl RecordPublicationDirector {
    pub(in super::super::super) fn admit_recovered_copy(
        &self,
        member: &RedoMember,
        projection: &PersistedPhysicalRecoveryProjection,
        recipe: PersistedExtentCopyRecipe,
        base: &DurablePhysicalRootManifest,
    ) -> Result<(), RecordAppendError> {
        let intent = recipe.intent();
        let lsn = member.binding.member().lsn_range().start().get();
        let successor = base.generation().checked_add(1).ok_or_else(damaged)?;
        if member.binding.group().member_count().get() != 1
            || projection.source_root_generation() != base.generation()
            || current_extent_source(&self.roots, base, intent.source().record())?
                != intent.source()
        {
            return Err(damaged());
        }
        let slot = self.compaction.lock_copy_obligation();
        let mut state = slot
            .as_ref()
            .ok_or_else(damaged)?
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if state.intent != Some((intent, recipe.intent_lsn(), recipe.intent_digest()))
            || state.publication_lsn != Some(lsn)
            || state.published_root.is_some()
        {
            return Err(damaged());
        }
        let reservation = state.reservation.clone();
        let mut destination = reservation.lock().unwrap_or_else(|e| e.into_inner());
        if !matches!(*destination, CopyDestination::PendingPublication) {
            return Err(damaged());
        }
        self.compaction
            .verify_recovered_copy_destination(&self.roots, recipe)?;
        *destination = CopyDestination::Published;
        state.published_root = Some(successor);
        let source = intent.source();
        self.roots.root_owner.restore_displaced(
            base.generation(),
            RetiredArtifact::Extent {
                extent: source.extent().get(),
                generation: source.extent_generation(),
                range: source.arena_range(),
            },
            source.arena_range().length(),
        );
        state.physical_growth.take();
        Ok(())
    }
}
