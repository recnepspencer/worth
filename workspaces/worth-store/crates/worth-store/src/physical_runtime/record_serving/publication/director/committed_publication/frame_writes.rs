//! Checkpoint writeback of one live committed frame. A write that fails
//! before its effect hands the frame back, so the collapse parks it instead
//! of dropping its dirty residency.

use worth_store_physical_backend::ArtifactRangeWriteDurabilityRequirement;
use worth_store_physical_format::{
    DurableRootSelector, RecordArtifactFile, RootSelectorIdentity, RootSelectorRole,
};

use super::super::RecordPublicationDirector;
use super::CommittedPublicationFailure;
use crate::physical_runtime::record_serving::{
    residency::{frame_ports::CandidateFrameRole, AdmittedDirtyFrame, PhysicalWritebackExecution},
    RecordPublicationStage, StagedCandidateFrame,
};

/// A failed frame write, with the frame when its residency came back.
pub(super) type FrameWriteFailure = (CommittedPublicationFailure, Option<StagedCandidateFrame>);

impl RecordPublicationDirector {
    /// Writes one live staged frame. `replacement` carries the bytes of a
    /// selector relinked to the retained root; its stale resident copy is
    /// dropped rather than published.
    pub(super) fn write_staged_frame(
        &self,
        frame: StagedCandidateFrame,
        replacement: Option<Vec<u8>>,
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
            debug_assert!(replacement.is_none(), "a selector starts its artifact");
            return self.write_back_staged_frame(frame);
        }
        let stage = match frame.role() {
            CandidateFrameRole::InlinePage | CandidateFrameRole::ExtentChunk => {
                RecordPublicationStage::CandidateDataWrite
            }
            _ => RecordPublicationStage::ManifestSynchronization,
        };
        let relinked = replacement.is_some();
        let bytes = replacement.unwrap_or_else(|| frame.bytes().to_vec());
        let allocation = worth_store_physical_format::RecordFrameCoordinate::new(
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
        if relinked {
            frame.discard();
            return Ok(());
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
                .admit(ready, None)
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
}

/// Re-encodes a selector of the published root so it links to `retained`,
/// the last root on media below it, instead of an intermediate root that was
/// never written. Both selectors stay reciprocal.
pub(super) fn relink_to_retained_root(bytes: &[u8], retained: u64) -> Option<Vec<u8>> {
    let selector = DurableRootSelector::decode(bytes).ok()?;
    let retained_identity = RootSelectorIdentity::new(retained)?;
    let relinked = match selector.role() {
        RootSelectorRole::Previous => DurableRootSelector::new(
            selector.store_identity(),
            selector.format(),
            retained_identity,
            RootSelectorRole::Previous,
            retained,
            selector.linked_selector(),
            selector.linked_root_generation(),
        ),
        RootSelectorRole::Current => DurableRootSelector::new(
            selector.store_identity(),
            selector.format(),
            selector.identity(),
            RootSelectorRole::Current,
            selector.root_generation(),
            Some(retained_identity),
            Some(retained),
        ),
    }?;
    Some(relinked.encode().to_vec())
}
