//! WAL-first commit: a candidate frame becomes committed resident bytes with
//! no write. Checkpoint later writes it back and publishes it clean.

use crate::physical_runtime::cache::staging::DirtyPhysicalFrame;
use worth_store_physical_format::{RecordArtifactFile, RecordFrameCoordinate};

use super::{
    CandidateFrame, CandidateFrameContractViolation, CandidateFrameCoordinate, CandidateFrameRole,
    RecoverableCandidateFrameWriteFailure, StoreCandidateFramePublicationSession,
};
use crate::physical_runtime::durability::WalBoundPhysicalDataFrame;
use crate::physical_runtime::record_serving::RecordAppendDenial;

/// One committed frame awaiting checkpoint writeback. Readers already hit its
/// bytes through the buffer pool; the lease keeps it resident and dirty.
///
/// Staging proves the resident copy against the submitted frame's exact bytes
/// and computes no digest: a data frame's effect settlement consumes the
/// digest its WAL basis already computed over those bytes
/// (`stage_wal_bound_frame`).
pub(in crate::physical_runtime) struct StagedCandidateFrame {
    coordinate: RecordFrameCoordinate,
    role: CandidateFrameRole,
    resident: DirtyPhysicalFrame,
}

/// Why one frame could not be staged; nothing was written either way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::physical_runtime) enum StagedCandidateFrameDenial {
    Contract(CandidateFrameContractViolation),
    Residency(RecordAppendDenial),
}

/// A staged WAL-bound data frame and the SHA-256 of its resident payload.
pub(in crate::physical_runtime) struct StagedWalBoundFrame {
    pub(in crate::physical_runtime) frame: StagedCandidateFrame,
    pub(in crate::physical_runtime) payload_digest: [u8; 32],
}

impl StoreCandidateFramePublicationSession<'_> {
    pub(in crate::physical_runtime::record_serving) fn stage_frame(
        &mut self,
        frame: CandidateFrame,
    ) -> Result<StagedCandidateFrame, StagedCandidateFrameDenial> {
        self.stage_frame_returning_bytes(frame)
            .map(|(staged, _)| staged)
    }

    /// Stages a WAL-bound data frame. Its basis hashed exactly `frame.bytes()`
    /// after the stamp, and staging proves the resident copy equal to those
    /// bytes, so the basis digest is the resident payload's SHA-256.
    pub(in crate::physical_runtime::record_serving) fn stage_wal_bound_frame(
        &mut self,
        role: CandidateFrameRole,
        frame: &WalBoundPhysicalDataFrame,
    ) -> Result<StagedWalBoundFrame, StagedCandidateFrameDenial> {
        let target = frame.basis().target().coordinate();
        let candidate = CandidateFrame::new(
            role,
            CandidateFrameCoordinate::new(target.artifact(), target.offset()),
            frame.bytes().to_vec(),
        );
        let staged = self.stage_frame(candidate)?;
        Ok(StagedWalBoundFrame {
            frame: staged,
            payload_digest: frame.basis().resulting_payload_digest(),
        })
    }

    /// Stages `frame` and hands back its submitted bytes, which the resident
    /// copy was proved equal to.
    pub(in crate::physical_runtime::record_serving) fn stage_frame_returning_bytes(
        &mut self,
        frame: CandidateFrame,
    ) -> Result<(StagedCandidateFrame, Vec<u8>), StagedCandidateFrameDenial> {
        let role = frame.role();
        let (resident, expectation, frame) =
            self.retain_submitted_frame::<()>(frame).map_err(denial)?;
        let target = resident.coordinate();
        let coordinate = RecordFrameCoordinate::new(
            target.artifact(),
            target.offset(),
            u32::try_from(resident.bytes().len())
                .expect("admitted candidate frame lengths are u32-bounded"),
        )
        .expect("admitted candidate frames are nonempty and offset-bounded");
        let resident = resident
            .into_dirty()
            .map_err(StagedCandidateFrameDenial::Residency)?;
        resident.expose_committed_candidate().map_err(|reason| {
            StagedCandidateFrameDenial::Residency(RecordAppendDenial::from_residency(reason))
        })?;
        self.resident_frames = self.resident_frames.saturating_add(1);
        self.resident_bytes = self
            .resident_bytes
            .saturating_add(expectation.frame_bytes());
        self.next_declaration += 1;
        let staged = StagedCandidateFrame {
            coordinate,
            role,
            resident,
        };
        Ok((staged, frame.into_bytes()))
    }
}

fn denial<EffectFailure>(
    failure: RecoverableCandidateFrameWriteFailure<EffectFailure>,
) -> StagedCandidateFrameDenial {
    match failure.into_cause() {
        super::CandidateFrameWriteFailure::Contract { violation, .. } => {
            StagedCandidateFrameDenial::Contract(violation)
        }
        super::CandidateFrameWriteFailure::Residency { denial, .. } => {
            StagedCandidateFrameDenial::Residency(denial)
        }
        super::CandidateFrameWriteFailure::Effect(_) => {
            StagedCandidateFrameDenial::Contract(CandidateFrameContractViolation::UnexpectedFrame)
        }
    }
}

impl StagedCandidateFrame {
    pub(in crate::physical_runtime) const fn coordinate(&self) -> RecordFrameCoordinate {
        self.coordinate
    }

    pub(in crate::physical_runtime) const fn artifact(&self) -> RecordArtifactFile {
        self.coordinate.artifact()
    }

    pub(in crate::physical_runtime::record_serving) const fn role(&self) -> CandidateFrameRole {
        self.role
    }

    pub(in crate::physical_runtime) fn byte_count(&self) -> u64 {
        self.resident.bytes().len() as u64
    }

    pub(in crate::physical_runtime::record_serving) fn bytes(&self) -> &[u8] {
        self.resident.bytes()
    }

    pub(in crate::physical_runtime::record_serving) fn into_resident(self) -> DirtyPhysicalFrame {
        self.resident
    }

    /// Drops a frame no published root reads. It was never written, so its
    /// residency is released without any media effect.
    pub(in crate::physical_runtime) fn discard(self) {
        let _ = self.resident.discard_candidate();
    }

    /// Separates the frame's identity from its resident lease, so a
    /// writeback that hands the lease back on failure restores the frame.
    pub(in crate::physical_runtime::record_serving) fn split(
        self,
    ) -> (StagedFrameIdentity, DirtyPhysicalFrame) {
        let identity = StagedFrameIdentity {
            coordinate: self.coordinate,
            role: self.role,
        };
        (identity, self.resident)
    }
}

/// A staged frame without its resident lease.
pub(in crate::physical_runtime::record_serving) struct StagedFrameIdentity {
    coordinate: RecordFrameCoordinate,
    role: CandidateFrameRole,
}

impl StagedFrameIdentity {
    pub(in crate::physical_runtime::record_serving) fn restore(
        self,
        resident: DirtyPhysicalFrame,
    ) -> StagedCandidateFrame {
        StagedCandidateFrame {
            coordinate: self.coordinate,
            role: self.role,
            resident,
        }
    }
}
