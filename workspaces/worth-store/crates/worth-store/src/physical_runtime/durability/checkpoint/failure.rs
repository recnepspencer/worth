use super::PhysicalCheckpointActionFailure;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PhysicalCheckpointCaptureFailureKind {
    SequenceExhausted,
    CheckpointCustodyUnavailable,
    CheckpointCustodyBacking(crate::physical_runtime::PhysicalRecoveryRejoinResidentDenial),
    RuntimeUnavailable,
    NoDurableWalSource,
    SourceAuthorityMismatch,
    ResidencyUnavailable,
    ResidencyAdmission(crate::physical_runtime::cache::staging::PhysicalResidencyDenial),
    RetainedWalTailUnavailable,
    RetainedWalTailLimitExceeded,
    BindingCompactionUnavailable,
    BindingCompactionCommitFailed,
    WorkSubmissionUnavailable,
    /// Checkpoint work was not admitted for dispatch before any effect; a
    /// later attempt may admit it.
    AdmissionUnavailable,
    /// The dispatch of checkpoint work was refused before any effect.
    DispatchRefused,
    CommandRejected,
    MediaDeniedBeforeEffect,
    CheckpointActionIndeterminate,
    CandidateContinuationFailed,
    WorkerPanicked,
    /// The committed WAL-first chain could not be published as the root this
    /// checkpoint certifies.
    CommittedRootPublicationFailed,
    /// The WAL source range could not be fully flushed, so the checkpoint
    /// would certify bytes a power loss can remove.
    WalSourceFlushFailed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PhysicalCheckpointCaptureFailurePosture {
    NoCandidateCreated,
    CandidateInspectionRequired,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PhysicalCheckpointCaptureFailure {
    kind: PhysicalCheckpointCaptureFailureKind,
    posture: PhysicalCheckpointCaptureFailurePosture,
}

impl PhysicalCheckpointCaptureFailure {
    pub(super) const fn before_candidate(kind: PhysicalCheckpointCaptureFailureKind) -> Self {
        Self {
            kind,
            posture: PhysicalCheckpointCaptureFailurePosture::NoCandidateCreated,
        }
    }

    pub(super) const fn candidate_requires_inspection(
        kind: PhysicalCheckpointCaptureFailureKind,
    ) -> Self {
        Self {
            kind,
            posture: PhysicalCheckpointCaptureFailurePosture::CandidateInspectionRequired,
        }
    }

    pub(super) fn from_initial_action(failure: PhysicalCheckpointActionFailure) -> Self {
        use PhysicalCheckpointActionFailure as Action;
        let kind = match failure {
            Action::RuntimeReleased => PhysicalCheckpointCaptureFailureKind::RuntimeUnavailable,
            Action::SubmissionDenied
            | Action::SubmissionDeferred
            | Action::SubmissionStale
            | Action::SubmissionFailed
            | Action::PreEffect => PhysicalCheckpointCaptureFailureKind::WorkSubmissionUnavailable,
            #[cfg(feature = "certification-test-authority")]
            Action::AdmissionUnavailable => {
                PhysicalCheckpointCaptureFailureKind::AdmissionUnavailable
            }
            Action::DispatchRefused => PhysicalCheckpointCaptureFailureKind::DispatchRefused,
            Action::Command => PhysicalCheckpointCaptureFailureKind::CommandRejected,
            Action::MediaDeniedBeforeEffect(_media) => {
                PhysicalCheckpointCaptureFailureKind::MediaDeniedBeforeEffect
            }
            Action::EffectRequiresInspection | Action::StaleOrForeignSettlement => {
                return Self::candidate_requires_inspection(
                    PhysicalCheckpointCaptureFailureKind::CheckpointActionIndeterminate,
                );
            }
        };
        Self::before_candidate(kind)
    }

    pub(super) fn kind(&self) -> PhysicalCheckpointCaptureFailureKind {
        self.kind.clone()
    }

    pub(super) const fn requires_inspection(&self) -> bool {
        matches!(
            self.posture,
            PhysicalCheckpointCaptureFailurePosture::CandidateInspectionRequired
        )
    }
}
