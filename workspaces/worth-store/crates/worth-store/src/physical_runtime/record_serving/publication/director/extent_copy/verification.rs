use super::super::{selected_segment_rewrite::damaged, RecordPublicationDirector};
use super::session::{CopyPhase, ExtentCopySession};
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

impl RecordPublicationDirector {
    /// Acquires one synchronized destination frame through scheduled physical
    /// work, then validates its exact C9 arena scope before publication.
    pub(super) fn verify_copy_quantum(
        &self,
        copy: &mut ExtentCopySession,
    ) -> Result<(), RecordAppendError> {
        let intent = copy.intent.ok_or_else(damaged)?;
        if copy.next_ordinal == 0 {
            copy.verified_membership = Some(self.verify_destination_manifest(intent)?);
            copy.next_ordinal = 1;
            return Ok(());
        }
        if copy.next_ordinal > intent.chunk_count() {
            let digest: [u8; 32] = copy.digest.clone().finalize().into();
            if digest != intent.source_digest() || copy.completed != intent.source().payload_bytes()
            {
                return Err(damaged());
            }
            copy.phase = CopyPhase::Complete;
            return Ok(());
        }
        let cursor = CopyChunkVerification {
            ordinal: copy.next_ordinal,
            completed: copy.completed,
            membership: copy.verified_membership.ok_or_else(damaged)?,
            intent_lsn: copy.durable.as_ref().ok_or_else(damaged)?.interval().2,
        };
        copy.completed += self.verify_destination_chunk(intent, cursor, &mut copy.digest)?;
        copy.next_ordinal += 1;
        Ok(())
    }

    pub(in crate::physical_runtime::record_serving::publication::director) fn verify_recovered_copy_destination(
        &self,
        recipe: worth_store_physical_format::PersistedExtentCopyRecipe,
    ) -> Result<(), RecordAppendError> {
        let intent = recipe.intent();
        let mut cursor = CopyChunkVerification {
            ordinal: 1,
            completed: 0,
            membership: self.verify_destination_manifest(intent)?,
            intent_lsn: recipe.intent_lsn(),
        };
        let mut digest = sha2::Sha256::new();
        for ordinal in 1..=intent.chunk_count() {
            cursor.ordinal = ordinal;
            cursor.completed += self.verify_destination_chunk(intent, cursor, &mut digest)?;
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
        intent: worth_store_physical_format::PhysicalExtentCopyIntent,
    ) -> Result<IntegrityValidatedExtentMembership, RecordAppendError> {
        let manifest = intent
            .destination_manifest(self.format.declaration())
            .ok_or_else(damaged)?;
        let range = intent.destination().arena_range();
        let artifact = RecordArtifactFile::ExtentArena {
            arena: range.arena().get(),
        };
        let expected = manifest.encode(self.format.declaration());
        let coordinate =
            RecordFrameCoordinate::new(artifact, range.offset(), expected.len() as u32)
                .ok_or_else(damaged)?;
        let scope_range =
            PhysicalByteRange::new(range.offset(), expected.len() as u64).map_err(|_| damaged())?;
        let (observed, failure) = self.read_copy_frame_fresh(coordinate)?;
        let input = UntrustedPhysicalArtifact::from_bounded_bytes(&observed);
        let scope = PhysicalArtifactScope::extent_manifest(
            self.durability.store_identity(),
            self.format.declaration(),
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
            .destination_manifest(self.format.declaration())
            .ok_or_else(damaged)?;
        let range = intent.destination().arena_range();
        let artifact = RecordArtifactFile::ExtentArena {
            arena: range.arena().get(),
        };
        let layout = ExtentArenaFrameLayout::new(self.format.declaration(), intent.alignment())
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
            self.durability.store_identity(),
            self.format.declaration(),
            coordinate,
            scope_range,
            range,
        );
        let (observed, failure) = self.read_copy_frame_fresh(frame)?;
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
        coordinate: RecordFrameCoordinate,
    ) -> Result<
        (
            Box<[u8]>,
            crate::physical_runtime::instance::PhysicalProjectionFailureCapability,
        ),
        RecordAppendError,
    > {
        self.residency
            .read_fresh_exact(coordinate)
            .map_err(|failure| match failure.failure() {
                CanonicalRecordReadFailure::Backend(_)
                | CanonicalRecordReadFailure::Terminal(_)
                | CanonicalRecordReadFailure::SettlementMismatch => damaged(),
                _ => RecordAppendError::Denied(RecordAppendDenial::PhysicalPressure),
            })
    }
}
