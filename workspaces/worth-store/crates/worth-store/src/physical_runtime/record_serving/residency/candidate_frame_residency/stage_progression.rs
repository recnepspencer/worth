//! WAL-first commit: a candidate frame becomes committed resident bytes with
//! no write. Checkpoint later writes it back and publishes it clean.

use sha2::{Digest, Sha256};
use worth_store_buffer_pool::DirtyPhysicalFrame;
use worth_store_physical_format::{RecordArtifactFile, RecordFrameCoordinate};

use super::{
    CandidateFrame, CandidateFrameContractViolation, CandidateFrameRole,
    RecoverableCandidateFrameWriteFailure, StoreCandidateFramePublicationSession,
};
use crate::physical_runtime::record_serving::RecordAppendDenial;

/// One committed frame awaiting checkpoint writeback. Readers already hit its
/// bytes through the buffer pool; the lease keeps it resident and dirty.
///
/// Staging proves the resident copy against the submitted frame's exact bytes
/// and computes no digest: only a data frame's effect settlement consumes
/// one, and it asks for it (`digest_resident_payload`).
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

impl StoreCandidateFramePublicationSession<'_> {
    pub(in crate::physical_runtime::record_serving) fn stage_frame(
        &mut self,
        frame: CandidateFrame,
    ) -> Result<StagedCandidateFrame, StagedCandidateFrameDenial> {
        let role = frame.role();
        let (resident, expectation, _frame) =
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
        Ok(StagedCandidateFrame {
            coordinate,
            role,
            resident,
        })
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

    /// SHA-256 of the resident bytes, computed on every call: the evidence a
    /// staged data frame settles its WAL-declared effect with.
    pub(in crate::physical_runtime) fn digest_resident_payload(&self) -> [u8; 32] {
        Sha256::digest(self.resident.bytes()).into()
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
