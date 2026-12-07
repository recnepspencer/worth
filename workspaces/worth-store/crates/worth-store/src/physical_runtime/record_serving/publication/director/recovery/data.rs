use std::num::{NonZeroU64, NonZeroUsize};

use worth_store_buffer_pool::PhysicalResidencyPool;
use worth_store_physical_format::RecordArtifactFile;

use super::staging_failure::stage_frame;
use super::{append_denial, discard, RecordPublicationDirector, StagingFailure};
use crate::physical_runtime::{
    durability::WalBoundPhysicalDataPlan,
    record_serving::{
        residency::frame_ports::{
            CandidateFrame, CandidateFrameCoordinate, CandidateFrameDeclaration,
            CandidateFrameRole, CandidateFrameSet,
        },
        StagedCandidateFrame,
    },
    recovery::replay_wal::{RedoMember, RedoPayload},
    RecoveryReplayReason as Replay,
};

impl RecordPublicationDirector {
    pub(super) fn stage_recovery_data(
        &self,
        group: &[RedoMember],
        rewrite: Option<&WalBoundPhysicalDataPlan>,
        generation: u64,
    ) -> Result<Vec<StagedCandidateFrame>, StagingFailure> {
        let mut inputs = Vec::new();
        let mut declarations = Vec::new();
        let mut inputs_with_targets = Vec::new();
        if let Some(rewrite) = rewrite {
            for frame in rewrite.frames().ok_or(Replay::RewriteBinding)? {
                inputs_with_targets.push((frame.basis().target().coordinate(), frame.bytes()));
            }
        } else {
            for member in group {
                if let RedoPayload::Projection { projection, .. } = &member.payload {
                    for frame in projection.frames().unwrap_or_default() {
                        inputs_with_targets.push((frame.coordinate(), frame.bytes()));
                    }
                }
            }
        }
        for (target, bytes) in inputs_with_targets {
            let coordinate = CandidateFrameCoordinate::new(target.artifact(), target.offset());
            let role = match target.artifact() {
                RecordArtifactFile::Segment { .. } => CandidateFrameRole::InlinePage,
                RecordArtifactFile::ExtentArena { .. } => CandidateFrameRole::ExtentChunk,
                _ => return Err(Replay::InvalidDataTarget.into()),
            };
            let declaration = CandidateFrameDeclaration::new(role, coordinate, target.length())
                .ok_or(Replay::InvalidDataDeclaration)?;
            inputs.push((role, coordinate, bytes));
            declarations.push(declaration);
        }
        let Some(count) = NonZeroUsize::new(declarations.len()) else {
            return Ok(Vec::new());
        };
        let set =
            CandidateFrameSet::new(generation, declarations).ok_or(Replay::InvalidFrameSet)?;
        let bytes = PhysicalResidencyPool::candidate_batch_operation_bytes(count)
            .and_then(|metadata| metadata.get().checked_add(set.total_frame_bytes()))
            .and_then(NonZeroU64::new)
            .ok_or(Replay::FrameBudgetOverflow)?;
        let allocation = self
            .residency
            .begin_foreground_write_operation(bytes)
            .map_err(StagingFailure::Residency)?;
        let mut session = self
            .residency
            .begin_candidate_publication(&allocation, set)
            .map_err(|failure| append_denial(Replay::InvalidFrameSet, failure))?;
        let mut frames = Vec::new();
        for (role, coordinate, frame) in inputs {
            match session.stage_frame(CandidateFrame::new(role, coordinate, frame.to_vec())) {
                Ok(frame) => frames.push(frame),
                Err(failure) => return Err(discard(frames, stage_frame(failure))),
            }
        }
        if session.require_complete().is_err() {
            return Err(discard(frames, Replay::IncompleteData.into()));
        }
        Ok(frames)
    }
}
