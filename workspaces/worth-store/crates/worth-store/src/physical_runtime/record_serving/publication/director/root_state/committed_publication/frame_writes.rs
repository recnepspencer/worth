//! Checkpoint writeback of one live committed frame, and of the published
//! root's selection tail. A frame write that fails before its effect hands
//! the frame back, so the collapse parks it instead of dropping its dirty
//! residency; a tail has no residency to park.

use worth_store_physical_backend::ArtifactRangeWriteDurabilityRequirement;
use worth_store_physical_format::{RecordArtifactFile, RecordFrameCoordinate};

use super::super::RootStateOwner;
use super::CommittedPublicationFailure;
use crate::physical_runtime::record_serving::{
    residency::{frame_ports::CandidateFrameRole, AdmittedDirtyFrame, PhysicalWritebackExecution},
    RecordPublicationStage, RootSelectionTail, StagedCandidateFrame,
};
use crate::physical_runtime::{
    PhysicalEffectIdentity, PhysicalRootPublicationWorkAction, PhysicalRootPublicationWorkScope,
    PhysicalWorkEffectFate, PhysicalWorkSettlementEvidence,
};
use std::collections::BTreeSet;

/// A failed frame write, with the frame when its residency came back.
pub(super) type FrameWriteFailure = (CommittedPublicationFailure, Option<StagedCandidateFrame>);

impl RootStateOwner {
    /// Writes the published root's selection tail, linked to `retained`, in
    /// write order; returns the artifacts it created.
    pub(super) fn write_selection_tail(
        &self,
        tail: RootSelectionTail,
        retained: u64,
    ) -> Result<[RecordArtifactFile; 3], CommittedPublicationFailure> {
        const FAILED: CommittedPublicationFailure = CommittedPublicationFailure::FrameWriteback;
        let frames = tail.linked_to(retained).ok_or(FAILED)?;
        let artifacts = frames.each_ref().map(|frame| frame.artifact);
        for frame in frames {
            let coordinate = RecordFrameCoordinate::new(
                frame.artifact,
                0,
                u32::try_from(frame.bytes.len()).map_err(|_| FAILED)?,
            )
            .ok_or(FAILED)?;
            self.mutation
                .prepare_new_artifact(
                    RecordPublicationStage::ManifestSynchronization,
                    coordinate,
                    frame.bytes,
                    None,
                )
                .and_then(|prepared| prepared.execute())
                .map_err(|_| FAILED)?;
        }
        Ok(artifacts)
    }

    /// Writes one live staged frame.
    pub(super) fn write_staged_frame(
        &self,
        frame: StagedCandidateFrame,
        allocations: &[crate::physical_runtime::record_serving::arena::UnreachedExtentAllocation],
    ) -> Result<(), FrameWriteFailure> {
        const FAILED: CommittedPublicationFailure = CommittedPublicationFailure::FrameWriteback;
        #[cfg(feature = "certification-test-authority")]
        if self
            .fail_next_committed_frame_write
            .swap(false, std::sync::atomic::Ordering::AcqRel)
        {
            return Err((FAILED, Some(frame)));
        }
        let coordinate = frame.coordinate();
        let new_artifact = coordinate.offset() == 0
            || matches!(
                coordinate.artifact(),
                RecordArtifactFile::ExtentArena { .. }
            );
        if !new_artifact {
            return self.write_back_staged_frame(frame);
        }
        let stage = match frame.role() {
            CandidateFrameRole::InlinePage | CandidateFrameRole::ExtentChunk => {
                RecordPublicationStage::CandidateDataWrite
            }
            _ => RecordPublicationStage::ManifestSynchronization,
        };
        let bytes = frame.bytes().to_vec();
        let allocation = RecordFrameCoordinate::new(
            coordinate.artifact(),
            coordinate.offset(),
            bytes.len() as u32,
        )
        .and_then(|coordinate| {
            allocations
                .iter()
                .find_map(|token| token.restrict(coordinate))
        });
        if self
            .mutation
            .prepare_new_artifact(stage, coordinate, bytes, allocation)
            .and_then(|prepared| prepared.execute())
            .is_err()
        {
            return Err((FAILED, Some(frame)));
        }
        // Past the write the bytes are on media; a refused clean
        // publication leaves nothing to restore.
        frame
            .into_resident()
            .complete_candidate_publication(self.residency.candidate_clean())
            .map(drop)
            .map_err(|_| (FAILED, None))
    }

    fn write_back_staged_frame(
        &self,
        frame: StagedCandidateFrame,
    ) -> Result<(), FrameWriteFailure> {
        const FAILED: CommittedPublicationFailure = CommittedPublicationFailure::FrameWriteback;
        let coordinate = frame.coordinate();
        let writeback = self.residency.writeback();
        let (identity, resident) = frame.split();
        let dirty = AdmittedDirtyFrame::candidate(coordinate, resident);
        // `Err(Some(_))`: the writeback failed and handed the dirty frame back.
        let written = (|| -> Result<(), Option<AdmittedDirtyFrame>> {
            let prepared = writeback
                .prepare(
                    dirty,
                    ArtifactRangeWriteDurabilityRequirement::BufferedWrite,
                )
                .map_err(|failure| Some(failure.into_dirty()))?;
            let ready = writeback
                .request_ready(prepared)
                .map_err(|failure| Some(failure.into_dirty()))?;
            let admitted = writeback
                .admit(ready)
                .map_err(|failure| Some(failure.into_dirty()))?;
            match writeback
                .execute(admitted)
                .map_err(|failure| Some(failure.into_dirty()))?
            {
                PhysicalWritebackExecution::Clean(_) => Ok(()),
                PhysicalWritebackExecution::Retryable(retry) => Err(Some((*retry).into_dirty())),
                PhysicalWritebackExecution::InspectionRequired(_) => Err(None),
            }
        })();
        written.map_err(|dirty| {
            (
                FAILED,
                dirty.map(|dirty| identity.restore(dirty.into_frame())),
            )
        })
    }
    /// Synchronizes every touched artifact before the catalog replacement
    /// (`candidate_synchronization`); any synchronization that failed, or
    /// that no worker took after a failure, refuses the publication.
    pub(super) fn synchronize_touched_artifacts(
        &self,
        identity: crate::physical_runtime::durability::PhysicalRootPublicationIdentity,
        touched: BTreeSet<worth_store_physical_format::RecordArtifactFile>,
    ) -> Result<(), CommittedPublicationFailure> {
        const FAILED: CommittedPublicationFailure =
            CommittedPublicationFailure::ArtifactSynchronization;
        let scopes = touched
            .into_iter()
            .map(|artifact| {
                let action =
                    PhysicalRootPublicationWorkAction::SynchronizeCandidateArtifact { artifact };
                PhysicalRootPublicationWorkScope::new(identity, action).ok_or(FAILED)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let results = self.synchronize_candidate_artifacts(&scopes);
        super::super::candidate_synchronization::every_effect_completed(&results)
            .then_some(())
            .ok_or(FAILED)
    }

    pub(super) fn execute_root_work(
        &self,
        identity: crate::physical_runtime::durability::PhysicalRootPublicationIdentity,
        action: PhysicalRootPublicationWorkAction,
        failure: CommittedPublicationFailure,
    ) -> Result<PhysicalEffectIdentity, CommittedPublicationFailure> {
        let scope = PhysicalRootPublicationWorkScope::new(identity, action).ok_or(failure)?;
        let settled = self.root_work.execute(scope).map_err(|_| failure)?;
        match settled.evidence() {
            PhysicalWorkSettlementEvidence::PublicationEffect { .. }
                if settled.evidence().fate() == PhysicalWorkEffectFate::PublicationCompleted =>
            {
                settled.effect_identity().ok_or(failure)
            }
            _ => Err(failure),
        }
    }
}
