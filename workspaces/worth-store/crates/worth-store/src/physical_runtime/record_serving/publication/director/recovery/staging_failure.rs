use crate::physical_runtime::cache::staging::PhysicalResidencyDenial;

use crate::physical_runtime::{
    durability::PhysicalMutationTerminalizationDenial,
    record_serving::{ArenaAllocationDenial, RecordAppendDenial, RecordAppendError},
    recovery::{refusal, replay_wal::RedoMember},
    RecoveryFailureKind, RecoveryMediaReason, RecoveryPolicyDenial, RecoveryReplayReason,
    RecoveryWalReason,
};

pub(super) enum StagingFailure {
    Corrupt(RecoveryWalReason),
    Policy(RecoveryPolicyDenial),
    Media(RecoveryMediaReason),
    Backend(worth_store_physical_backend::ArtifactTreeFailure),
    Residency(PhysicalResidencyDenial),
    Limit {
        limit: &'static str,
        observed: u64,
        cap: u64,
    },
}

impl From<RecoveryReplayReason> for StagingFailure {
    fn from(reason: RecoveryReplayReason) -> Self {
        Self::Corrupt(RecoveryWalReason::Replay(reason))
    }
}

impl StagingFailure {
    pub(super) fn report(self, member: &RedoMember) -> RecoveryFailureKind {
        match self {
            Self::Corrupt(reason) => RecoveryFailureKind::CorruptWalTail {
                segment_id: member.segment,
                offset: member.offset,
                reason,
            },
            Self::Policy(reason) => RecoveryFailureKind::PolicyDenied(reason),
            Self::Media(reason) => RecoveryFailureKind::MediaIoError {
                op: "stage WAL replay",
                reason,
            },
            Self::Backend(failure) => RecoveryFailureKind::media("stage WAL replay", failure),
            Self::Residency(failure) => {
                refusal::residency(failure.into(), member.payload.source_root_generation())
            }
            Self::Limit {
                limit,
                observed,
                cap,
            } => RecoveryFailureKind::ResourceLimitExceeded {
                limit,
                observed,
                cap,
            },
        }
    }
}

pub(super) fn arena(denial: ArenaAllocationDenial) -> StagingFailure {
    match denial {
        ArenaAllocationDenial::RangeBudget { required, maximum } => StagingFailure::Limit {
            limit: "replay arena ranges",
            observed: required as u64,
            cap: maximum as u64,
        },
        ArenaAllocationDenial::Capacity | ArenaAllocationDenial::EvacuationBusy => {
            StagingFailure::Policy(RecoveryPolicyDenial::ReplayArena(denial))
        }
        ArenaAllocationDenial::InvalidGeometry
        | ArenaAllocationDenial::Overlap
        | ArenaAllocationDenial::StaleReservation => {
            RecoveryReplayReason::ExtentReservation(denial).into()
        }
    }
}

pub(super) fn release(
    denial: crate::physical_runtime::ReleaseCertificateCapacityDenial,
) -> StagingFailure {
    use crate::physical_runtime::ReleaseCertificateCapacityDenial as Denial;
    match denial {
        Denial::CapacityExhausted | Denial::Resident(_) => {
            StagingFailure::Policy(RecoveryPolicyDenial::ReleaseCustodyCapacity)
        }
        _ => RecoveryReplayReason::ReleaseCustodyRequired.into(),
    }
}

pub(super) fn append_denial(
    stage: RecoveryReplayReason,
    denial: RecordAppendDenial,
) -> StagingFailure {
    append(stage, RecordAppendError::Denied(denial))
}

pub(super) fn append(stage: RecoveryReplayReason, error: RecordAppendError) -> StagingFailure {
    use RecordAppendDenial as Denial;
    match error {
        RecordAppendError::Denied(Denial::BackendUnavailable(failure)) => {
            StagingFailure::Backend(failure)
        }
        RecordAppendError::Denied(Denial::ResidencyUnavailable(failure)) => {
            StagingFailure::Policy(RecoveryPolicyDenial::Residency(failure))
        }
        RecordAppendError::Denied(Denial::ArenaAllocationUnavailable(denial)) => arena(denial),
        RecordAppendError::Denied(Denial::BatchByteLimitExceeded {
            required_bytes,
            maximum_bytes,
        }) => StagingFailure::Limit {
            limit: "replay append bytes",
            observed: required_bytes,
            cap: maximum_bytes,
        },
        RecordAppendError::Denied(
            Denial::PlacementFormatMismatch | Denial::ManifestCapacityMigrationRequired,
        ) => StagingFailure::Policy(RecoveryPolicyDenial::ReplayPlacementRejected),
        RecordAppendError::Denied(
            Denial::PhysicalPressure
            | Denial::RetentionPressure
            | Denial::PlanningAllocationUnavailable { .. }
            | Denial::BatchRecordLimitExceeded
            | Denial::RecordTooLarge,
        )
        | RecordAppendError::PhysicalPressure { .. } => {
            StagingFailure::Policy(RecoveryPolicyDenial::ReplayAppend(Box::new(error)))
        }
        RecordAppendError::Denied(Denial::IdentityEntropyUnavailable) => {
            StagingFailure::Media(RecoveryMediaReason::IdentityEntropyUnavailable)
        }
        RecordAppendError::Denied(Denial::PublicationAuthorityReleased) => {
            StagingFailure::Media(RecoveryMediaReason::RuntimeReleased)
        }
        error => StagingFailure::Corrupt(RecoveryWalReason::Append {
            stage,
            failure: Box::new(error),
        }),
    }
}

pub(super) fn settlement(denial: PhysicalMutationTerminalizationDenial) -> StagingFailure {
    use PhysicalMutationTerminalizationDenial as Denial;
    use RecoveryReplayReason as Replay;
    match denial {
        Denial::AuthorityReleased => StagingFailure::Media(RecoveryMediaReason::RuntimeReleased),
        Denial::BindingMismatch => Replay::SettlementBindingMismatch.into(),
        Denial::CompletionBeforeWalBinding => Replay::SettlementBeforeWalBinding.into(),
        Denial::AlreadyTerminal => Replay::SettlementAlreadyTerminal.into(),
    }
}

pub(super) fn stage_frame(
    failure: crate::physical_runtime::record_serving::frames::candidate_frame_residency::StagedCandidateFrameDenial,
) -> StagingFailure {
    use crate::physical_runtime::record_serving::frames::candidate_frame_residency::StagedCandidateFrameDenial;
    match failure {
        StagedCandidateFrameDenial::Contract(_) => RecoveryReplayReason::StageDataFrame.into(),
        StagedCandidateFrameDenial::Residency(denial) => {
            append_denial(RecoveryReplayReason::StageDataFrame, denial)
        }
    }
}
