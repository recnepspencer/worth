use crate::physical_runtime::{
    record_serving::{
        frames::frame_load_failure::{FrameLoadFailure, FrameLoadFailureKind},
        CanonicalRecordReadFailure,
    },
    PhysicalDispatchDenial, PhysicalWorkPreEffectDenial,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalFrameReadFailure {
    PhysicalWork(PhysicalFrameWorkFailure),
    Backend(worth_store_physical_backend::ArtifactTreeFailure),
    Residency(crate::physical_runtime::cache::staging::PhysicalResidencyDenial),
    AccessLimitExceeded,
    ArtifactLengthMismatch,
    InvalidCoordinate,
    ReturnedFrameIdentityMismatch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalFrameWorkFailure {
    RuntimeReleased,
    InvalidCoordinate,
    SubmissionRejected,
    PreEffect(PhysicalWorkPreEffectDenial),
    Dispatch(PhysicalDispatchDenial),
    CommandRejected,
    Backend(worth_store_physical_backend::ArtifactTreeFailure),
    Terminal(crate::physical_runtime::PhysicalWorkTerminalCause),
    CompletionContradicted,
    SettlementMismatch,
}

impl From<FrameLoadFailure> for PhysicalFrameReadFailure {
    fn from(failure: FrameLoadFailure) -> Self {
        match failure.kind() {
            FrameLoadFailureKind::Backend(failure) => Self::Backend(failure),
            FrameLoadFailureKind::Work(failure) => Self::PhysicalWork(failure.into()),
            FrameLoadFailureKind::Residency(failure) => Self::Residency(failure),
            FrameLoadFailureKind::AccessLimitExceeded => Self::AccessLimitExceeded,
            FrameLoadFailureKind::ArtifactLengthMismatch => Self::ArtifactLengthMismatch,
            FrameLoadFailureKind::InvalidCoordinate => Self::InvalidCoordinate,
            FrameLoadFailureKind::ReturnedFrameIdentityMismatch => {
                Self::ReturnedFrameIdentityMismatch
            }
        }
    }
}

impl From<CanonicalRecordReadFailure> for PhysicalFrameWorkFailure {
    fn from(failure: CanonicalRecordReadFailure) -> Self {
        match failure {
            CanonicalRecordReadFailure::RuntimeReleased => Self::RuntimeReleased,
            CanonicalRecordReadFailure::InvalidCoordinate => Self::InvalidCoordinate,
            CanonicalRecordReadFailure::SubmissionRejected => Self::SubmissionRejected,
            CanonicalRecordReadFailure::PreEffect(failure) => Self::PreEffect(failure),
            CanonicalRecordReadFailure::Dispatch(failure) => Self::Dispatch(failure),
            CanonicalRecordReadFailure::Command(_) => Self::CommandRejected,
            CanonicalRecordReadFailure::Backend(failure) => Self::Backend(failure),
            CanonicalRecordReadFailure::Terminal(cause) => Self::Terminal(cause),
            CanonicalRecordReadFailure::CompletionContradicted => Self::CompletionContradicted,
            CanonicalRecordReadFailure::SettlementMismatch => Self::SettlementMismatch,
        }
    }
}
