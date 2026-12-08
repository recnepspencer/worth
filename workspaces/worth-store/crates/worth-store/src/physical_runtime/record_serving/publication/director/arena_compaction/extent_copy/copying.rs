use super::super::super::{root_state::RootStateOwner, selected_segment_rewrite::damaged};
use super::super::ArenaCompactionOwner;
use super::{
    advance::{CopyProducer, ExtentCopySession, PhysicalExtentCopyPhase},
    ExtentCopySynchronization,
};
use crate::physical_runtime::record_serving::{
    RecordAppendDenial, RecordAppendError, RecordPublicationStage,
};
use crate::physical_runtime::{
    PhysicalBackgroundFamily, PhysicalPublicationEffect, PhysicalWorkSettlementEvidence,
};
use sha2::Digest;
use worth_store_physical_format::{
    prepare_extent_chunk, ExtentArenaFrameLayout, ExtentChunkFrame, PhysicalPageLsn,
    RecordArtifactFile, RecordFrameCoordinate,
};

impl ArenaCompactionOwner {
    pub(super) fn copy_frame_quantum(
        &self,
        roots: &RootStateOwner,
        copy: &mut ExtentCopySession,
    ) -> Result<(), RecordAppendError> {
        let intent = copy.intent.ok_or_else(damaged)?;
        let format = roots.format.declaration();
        let range = intent.destination().arena_range();
        let layout = ExtentArenaFrameLayout::new(format, intent.alignment()).ok_or_else(damaged)?;
        let manifest = intent.destination_manifest(format).ok_or_else(damaged)?;
        if copy.pending.is_none() {
            let Some(payload) = copy
                .cursor
                .next_chunk(&copy.allocation)
                .map_err(RecordAppendError::StreamFailed)?
            else {
                let digest: [u8; 32] = copy.digest.clone().finalize().into();
                if digest != intent.source_digest()
                    || copy.completed != intent.source().payload_bytes()
                    || copy.next_ordinal != intent.chunk_count() + 1
                {
                    return Err(damaged());
                }
                copy.phase = PhysicalExtentCopyPhase::Manifest;
                return Ok(());
            };
            let chunk = ExtentChunkFrame::of(manifest, layout, copy.next_ordinal)
                .filter(|chunk| {
                    chunk.coordinate().logical_offset() == copy.completed
                        && chunk.payload_bytes() as usize == payload.len()
                })
                .ok_or_else(damaged)?;
            let mut frame = prepare_extent_chunk(format, chunk.coordinate(), payload.len())
                .map_err(|_| damaged())?;
            frame.payload_mut().copy_from_slice(payload);
            copy.digest.update(payload);
            copy.completed += payload.len() as u64;
            let bytes = frame
                .into_data_frame()
                .seal(PhysicalPageLsn::new(
                    copy.durable.as_ref().ok_or_else(damaged)?.interval().2,
                ))
                .into_bytes();
            if bytes.len() != chunk.length() as usize {
                return Err(damaged());
            }
            let offset = range
                .offset()
                .checked_add(chunk.offset())
                .ok_or_else(damaged)?;
            let coordinate = RecordFrameCoordinate::new(
                RecordArtifactFile::ExtentArena {
                    arena: range.arena().get(),
                },
                offset,
                chunk.length(),
            )
            .ok_or_else(damaged)?;
            copy.pending = Some((coordinate, bytes));
        }
        self.write_copy_pending(roots, copy)?;
        copy.next_ordinal += 1;
        Ok(())
    }

    pub(super) fn copy_manifest_quantum(
        &self,
        roots: &RootStateOwner,
        copy: &mut ExtentCopySession,
    ) -> Result<(), RecordAppendError> {
        if copy.pending.is_none() {
            let intent = copy.intent.ok_or_else(damaged)?;
            let bytes = intent
                .destination_manifest(roots.format.declaration())
                .ok_or_else(damaged)?
                .encode(roots.format.declaration());
            let range = intent.destination().arena_range();
            let coordinate = RecordFrameCoordinate::new(
                RecordArtifactFile::ExtentArena {
                    arena: range.arena().get(),
                },
                range.offset(),
                bytes.len() as u32,
            )
            .ok_or_else(damaged)?;
            copy.pending = Some((coordinate, bytes));
        }
        self.write_copy_pending(roots, copy)?;
        copy.phase = PhysicalExtentCopyPhase::Synchronizing;
        Ok(())
    }

    fn write_copy_pending(
        &self,
        roots: &RootStateOwner,
        copy: &mut ExtentCopySession,
    ) -> Result<(), RecordAppendError> {
        let (coordinate, bytes) = copy.pending.as_ref().ok_or_else(damaged)?;
        let family = match copy.producer {
            CopyProducer::ArenaEvacuation => PhysicalBackgroundFamily::Compaction,
            CopyProducer::BlobMovement => PhysicalBackgroundFamily::BlobMovement,
        };
        let prepared = roots
            .mutation
            .prepare_background_extent_artifact(
                family,
                RecordPublicationStage::CandidateDataWrite,
                *coordinate,
                bytes,
                copy.reservation.unreached_allocation(),
            )
            .map_err(|failure| copy_work_failure(copy.producer, failure))?;
        let completed = prepared
            .execute()
            .map_err(|failure| copy_work_failure(copy.producer, failure))?;
        copy.writes
            .as_mut()
            .ok_or_else(damaged)?
            .observe(
                roots.durability.store_identity(),
                *coordinate,
                bytes,
                completed.into_physical(),
            )
            .map_err(|_| damaged())?;
        copy.pending = None;
        Ok(())
    }

    pub(super) fn synchronize_extent_copy(
        &self,
        roots: &RootStateOwner,
        copy: &mut ExtentCopySession,
    ) -> Result<(), RecordAppendError> {
        let intent = copy.intent.ok_or_else(damaged)?;
        let artifact = RecordArtifactFile::ExtentArena {
            arena: intent.destination().arena_range().arena().get(),
        };
        let (file, file_work) = self.copy_sync_effect(
            roots,
            artifact,
            PhysicalPublicationEffect::SynchronizeArtifact,
        )?;
        let (parent, parent_work) = self.copy_sync_effect(
            roots,
            artifact,
            PhysicalPublicationEffect::SynchronizeArtifactParent,
        )?;
        copy.synchronization = Some(
            ExtentCopySynchronization::new(intent, file, parent, file_work, parent_work)
                .map_err(|_| damaged())?,
        );
        copy.digest = sha2::Sha256::new();
        copy.completed = 0;
        copy.next_ordinal = 0;
        copy.phase = PhysicalExtentCopyPhase::Verifying;
        Ok(())
    }

    fn copy_sync_effect(
        &self,
        roots: &RootStateOwner,
        artifact: RecordArtifactFile,
        effect: PhysicalPublicationEffect,
    ) -> Result<
        (
            crate::physical_runtime::CompletedPhysicalPublicationEffect,
            crate::physical_runtime::PhysicalWorkIdentity,
        ),
        RecordAppendError,
    > {
        let settled = roots
            .root_work
            .execute_record_effect(artifact, effect, None)
            .map_err(|_| damaged())?;
        let identity = settled.intent().identity();
        if settled
            .effect_identity()
            .is_none_or(|effect| effect.work() != identity)
        {
            return Err(damaged());
        }
        match settled.into_evidence() {
            PhysicalWorkSettlementEvidence::PublicationEffect {
                physical,
                completion: crate::physical_runtime::PhysicalDispatchCompletion::Bound,
            } => Ok((physical, identity)),
            _ => Err(damaged()),
        }
    }
}

fn copy_work_failure(
    producer: CopyProducer,
    failure: crate::physical_runtime::record_serving::CanonicalRecordMutationFailure,
) -> RecordAppendError {
    match producer {
        CopyProducer::BlobMovement => RecordAppendError::Denied(
            RecordAppendDenial::PhysicalWorkUnavailable(Box::new(failure.evidence())),
        ),
        CopyProducer::ArenaEvacuation => damaged(),
    }
}
