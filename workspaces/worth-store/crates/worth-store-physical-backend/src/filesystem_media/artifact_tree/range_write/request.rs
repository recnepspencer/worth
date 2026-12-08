use worth_store_physical_format::RecordFrameCoordinate;

use super::{
    ArtifactRangeWriteDurabilityRequirement, ArtifactTreeFailure, ArtifactTreeFailureKind,
    ArtifactTreeFile,
};

#[derive(Clone, Copy)]
pub(super) enum ArtifactRangeWritePosture {
    ExistingRange,
    AppendAtEof,
    ArenaRange,
    CandidatePrefix,
}

#[derive(Clone, Copy)]
pub(super) struct ArtifactRangeWriteRequest<'a> {
    pub(super) artifact: &'a ArtifactTreeFile,
    pub(super) coordinate: RecordFrameCoordinate,
    pub(super) bytes: &'a [u8],
    pub(super) durability: ArtifactRangeWriteDurabilityRequirement,
    pub(super) posture: ArtifactRangeWritePosture,
}

impl<'a> ArtifactRangeWriteRequest<'a> {
    pub(super) const fn existing(
        artifact: &'a ArtifactTreeFile,
        coordinate: RecordFrameCoordinate,
        bytes: &'a [u8],
        durability: ArtifactRangeWriteDurabilityRequirement,
    ) -> Self {
        Self {
            artifact,
            coordinate,
            bytes,
            durability,
            posture: ArtifactRangeWritePosture::ExistingRange,
        }
    }

    pub(super) const fn append(
        artifact: &'a ArtifactTreeFile,
        coordinate: RecordFrameCoordinate,
        bytes: &'a [u8],
        durability: ArtifactRangeWriteDurabilityRequirement,
    ) -> Self {
        Self {
            artifact,
            coordinate,
            bytes,
            durability,
            posture: ArtifactRangeWritePosture::AppendAtEof,
        }
    }

    pub(super) fn validate(self) -> Result<u64, ArtifactTreeFailure> {
        if self.bytes.len() != self.coordinate.length() as usize
            || self.artifact.file_name != self.coordinate.artifact().file_name()
        {
            return Err(ArtifactTreeFailure::structural(
                ArtifactTreeFailureKind::AccessLimitExceeded,
            ));
        }
        self.coordinate
            .offset()
            .checked_add(self.bytes.len() as u64)
            .ok_or_else(|| {
                ArtifactTreeFailure::structural(ArtifactTreeFailureKind::AccessLimitExceeded)
            })
    }

    pub(super) const fn accepts_file_length(self, length: u64, end: u64) -> bool {
        match self.posture {
            ArtifactRangeWritePosture::ExistingRange => end <= length,
            ArtifactRangeWritePosture::AppendAtEof => self.coordinate.offset() == length,
            ArtifactRangeWritePosture::ArenaRange => true,
            ArtifactRangeWritePosture::CandidatePrefix => {
                self.coordinate.offset() == 0 && length <= end
            }
        }
    }
}
