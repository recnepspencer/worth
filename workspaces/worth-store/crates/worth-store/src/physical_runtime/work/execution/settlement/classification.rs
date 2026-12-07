use crate::physical_runtime::PhysicalDispatchCompletion;
use worth_store_physical_backend::{
    ArtifactTreeFailureKind, CompletedArtifactRangeRead, CompletedArtifactRangeWrite,
    IndeterminateArtifactRangeWrite, MediaOperationRole,
};

use super::{
    PhysicalWorkCompletionPosture, PhysicalWorkEffectFate, PhysicalWorkHealthRevocation,
    PhysicalWorkNoEffectEvidence, PhysicalWorkPublicationResiduePosture,
    PhysicalWorkSettlementEvidence, PhysicalWorkTerminalCause, PhysicalWorkTerminalFailure,
};
use crate::physical_runtime::work::{
    DispatchedPhysicalWork, PhysicalExecutorOutcome, PhysicalWorkOperationFamily,
    PhysicalWorkRecoveryDisposition, PhysicalWorkRecoveryTarget,
};

mod checkpoint;
pub(in crate::physical_runtime::work::execution::settlement) mod publication;
#[cfg(feature = "recovery-runtime-owner")]
mod recovery;
mod wal;
mod wal_reclamation;

pub(super) fn classify(
    dispatched: &DispatchedPhysicalWork,
    outcome: PhysicalExecutorOutcome,
) -> PhysicalWorkSettlementEvidence {
    match outcome {
        PhysicalExecutorOutcome::InspectionObserved {
            physical,
            bytes,
            completion,
        } if dispatched.matches_inspection(&physical)
            && bytes.len() == physical.range().length() as usize =>
        {
            PhysicalWorkSettlementEvidence::Inspection {
                physical,
                bytes,
                completion,
            }
        }
        PhysicalExecutorOutcome::InspectionDenied(failure)
            if dispatched.intent().scope().inspection_target().is_some() =>
        {
            PhysicalWorkSettlementEvidence::InspectionDenied(failure)
        }
        PhysicalExecutorOutcome::DeniedBeforeEffect { failure } => {
            PhysicalWorkSettlementEvidence::NoEffect(PhysicalWorkNoEffectEvidence { failure })
        }
        PhysicalExecutorOutcome::MetadataCompleted {
            physical,
            completion,
        } if dispatched.matches_metadata(physical) => PhysicalWorkSettlementEvidence::Metadata {
            physical,
            completion,
        },
        PhysicalExecutorOutcome::ReadCompleted {
            physical,
            bytes,
            completion,
        } if dispatched.matches_read(physical) => {
            classify_completed_read(dispatched, physical, bytes, completion)
        }
        PhysicalExecutorOutcome::WriteCompleted {
            physical,
            completion,
        } if dispatched.matches_write(&physical) => {
            classify_completed_write(dispatched, physical, completion, false)
        }
        PhysicalExecutorOutcome::ResidencyWritebackCompleted {
            physical,
            completion,
        } if dispatched.matches_write(&physical) => PhysicalWorkSettlementEvidence::Write {
            physical,
            completion,
        },
        PhysicalExecutorOutcome::PublicationCompleted {
            physical,
            completion,
        } if dispatched.matches_write(&physical) => {
            classify_completed_write(dispatched, physical, completion, true)
        }
        PhysicalExecutorOutcome::NewArtifactCompleted {
            physical,
            coordinate,
            completion,
        } if dispatched.matches_new_artifact(&physical, coordinate) => {
            publication::classify_completed_new_artifact(
                dispatched, physical, coordinate, completion,
            )
        }
        #[cfg(feature = "recovery-runtime-owner")]
        PhysicalExecutorOutcome::RecoveryStagingCompleted {
            physical,
            completion,
        } if dispatched.matches_recovery_staging(&physical) => {
            PhysicalWorkSettlementEvidence::RecoveryStaging {
                physical,
                completion,
            }
        }
        PhysicalExecutorOutcome::PublicationEffectCompleted {
            physical,
            completion,
        } if dispatched.matches_publication_effect(&physical) => {
            publication::classify_completed_publication_effect(dispatched, physical, completion)
        }
        PhysicalExecutorOutcome::WalAppendCompleted {
            physical,
            completion,
        } if dispatched.matches_wal_append(&physical) => {
            wal::classify_completed_wal_append(dispatched, physical, completion)
        }
        PhysicalExecutorOutcome::WalSegmentCreateCompleted {
            physical,
            completion,
        } if dispatched.matches_wal_segment_create(&physical) => {
            wal::classify_completed_wal_segment_create(dispatched, physical, completion)
        }
        PhysicalExecutorOutcome::WalBarrierCompleted {
            physical,
            completion,
        } if dispatched.matches_wal_barrier(&physical) => {
            wal::classify_completed_wal_barrier(dispatched, physical, completion)
        }
        PhysicalExecutorOutcome::CheckpointCompleted {
            physical,
            completion,
        } if checkpoint::matches_completed(dispatched, &physical) => {
            checkpoint::classify_completed(dispatched, physical, completion)
        }
        PhysicalExecutorOutcome::WalReclamationCompleted {
            physical,
            completion,
        } if wal_reclamation::matches_completed(dispatched, &physical) => {
            wal_reclamation::classify_completed(dispatched, physical, completion)
        }
        PhysicalExecutorOutcome::Indeterminate(physical)
            if dispatched.matches_indeterminate(physical) =>
        {
            indeterminate_terminal(dispatched, physical)
        }
        PhysicalExecutorOutcome::NewArtifactIndeterminate {
            physical,
            coordinate,
        } if dispatched.matches_new_artifact_indeterminate(&physical, coordinate) => {
            publication::indeterminate_new_artifact(dispatched, physical, coordinate)
        }
        #[cfg(feature = "recovery-runtime-owner")]
        PhysicalExecutorOutcome::RecoveryStagingIndeterminate(physical)
            if dispatched.matches_recovery_staging_indeterminate(&physical) =>
        {
            let coordinate = dispatched
                .coordinate()
                .expect("recovery staging work has one exact coordinate");
            recovery::indeterminate_recovery_staging(dispatched, physical, coordinate)
        }
        PhysicalExecutorOutcome::PublicationEffectIndeterminate(physical)
            if dispatched.matches_publication_effect_indeterminate(&physical) =>
        {
            publication::indeterminate_publication_effect(dispatched, physical)
        }
        PhysicalExecutorOutcome::WalAppendIndeterminate(physical)
            if dispatched.matches_wal_append_indeterminate(&physical) =>
        {
            wal::indeterminate_wal_append(dispatched, physical)
        }
        PhysicalExecutorOutcome::WalSegmentCreateIndeterminate(physical)
            if dispatched.matches_wal_segment_create_indeterminate(&physical) =>
        {
            wal::indeterminate_wal_segment_create(dispatched, physical)
        }
        PhysicalExecutorOutcome::WalBarrierIndeterminate(physical)
            if dispatched.matches_wal_barrier_indeterminate(&physical) =>
        {
            wal::indeterminate_wal_barrier(dispatched, physical)
        }
        PhysicalExecutorOutcome::CheckpointIndeterminate(physical)
            if checkpoint::matches_indeterminate(dispatched, &physical) =>
        {
            checkpoint::classify_indeterminate(dispatched, physical)
        }
        PhysicalExecutorOutcome::WalReclamationIndeterminate(physical)
            if wal_reclamation::matches_indeterminate(dispatched, &physical) =>
        {
            wal_reclamation::classify_indeterminate(dispatched, physical)
        }
        _ => PhysicalWorkSettlementEvidence::StaleOrForeign,
    }
}

fn classify_completed_read(
    dispatched: &DispatchedPhysicalWork,
    physical: CompletedArtifactRangeRead,
    bytes: Box<[u8]>,
    completion: PhysicalDispatchCompletion,
) -> PhysicalWorkSettlementEvidence {
    let expected = u64::from(physical.coordinate().length());
    if physical.completed_bytes() == expected && bytes.len() as u64 == expected {
        return PhysicalWorkSettlementEvidence::Read {
            physical,
            bytes,
            completion,
        };
    }
    PhysicalWorkSettlementEvidence::TerminalFailure(PhysicalWorkTerminalFailure {
        identity: dispatched.intent().identity(),
        effect_fate: PhysicalWorkEffectFate::ReadIncomplete,
        target: PhysicalWorkRecoveryTarget::Range(physical.coordinate()),
        completed_bytes: physical.completed_bytes(),
        backend_operation: physical.operation(),
        backend_role: MediaOperationRole::PositionedRead,
        completion: completion_posture(completion),
        publication_residue: PhysicalWorkPublicationResiduePosture::NotApplicable,
        recovery: PhysicalWorkRecoveryDisposition::InspectionRequired,
        cause: PhysicalWorkTerminalCause::IncompleteRead {
            expected,
            completed: physical.completed_bytes(),
        },
    })
}

fn indeterminate_terminal(
    dispatched: &DispatchedPhysicalWork,
    physical: IndeterminateArtifactRangeWrite,
) -> PhysicalWorkSettlementEvidence {
    PhysicalWorkSettlementEvidence::TerminalFailure(PhysicalWorkTerminalFailure {
        identity: dispatched.intent().identity(),
        effect_fate: PhysicalWorkEffectFate::Indeterminate,
        target: PhysicalWorkRecoveryTarget::Range(physical.coordinate()),
        completed_bytes: physical.completed_bytes(),
        backend_operation: physical.operation(),
        backend_role: MediaOperationRole::PositionedWrite,
        completion: PhysicalWorkCompletionPosture::NotObserved,
        publication_residue: indeterminate_publication_residue(dispatched),
        recovery: PhysicalWorkRecoveryDisposition::InspectionRequired,
        cause: PhysicalWorkTerminalCause::Backend(physical.failure()),
    })
}

pub(super) fn health_revocation(
    dispatched: &DispatchedPhysicalWork,
    evidence: &PhysicalWorkSettlementEvidence,
) -> Option<PhysicalWorkHealthRevocation> {
    let fate = evidence.fate();
    requires_health_revocation(evidence, fate).then_some(PhysicalWorkHealthRevocation {
        identity: dispatched.intent().identity(),
        fate,
        recovery: PhysicalWorkRecoveryDisposition::InspectionRequired,
    })
}

fn requires_health_revocation(
    evidence: &PhysicalWorkSettlementEvidence,
    fate: PhysicalWorkEffectFate,
) -> bool {
    matches!(
        fate,
        PhysicalWorkEffectFate::Indeterminate
            | PhysicalWorkEffectFate::WrittenButCompletionContradicted
            | PhysicalWorkEffectFate::StaleOrForeignOutcome
    ) || matches!(evidence, PhysicalWorkSettlementEvidence::TerminalFailure(_))
        || matches!(
            evidence,
            PhysicalWorkSettlementEvidence::NoEffect(evidence)
                if evidence.failure().kind() == ArtifactTreeFailureKind::Damaged
        )
}

fn classify_completed_write(
    dispatched: &DispatchedPhysicalWork,
    physical: CompletedArtifactRangeWrite,
    completion: PhysicalDispatchCompletion,
    publication: bool,
) -> PhysicalWorkSettlementEvidence {
    if matches!(completion, PhysicalDispatchCompletion::Bound) {
        if publication {
            PhysicalWorkSettlementEvidence::Publication {
                physical,
                completion,
            }
        } else {
            PhysicalWorkSettlementEvidence::Write {
                physical,
                completion,
            }
        }
    } else {
        terminal_completion_failure(dispatched, physical, publication)
    }
}

fn terminal_completion_failure(
    dispatched: &DispatchedPhysicalWork,
    physical: CompletedArtifactRangeWrite,
    publication: bool,
) -> PhysicalWorkSettlementEvidence {
    PhysicalWorkSettlementEvidence::TerminalFailure(PhysicalWorkTerminalFailure {
        identity: dispatched.intent().identity(),
        effect_fate: PhysicalWorkEffectFate::WrittenButCompletionContradicted,
        target: PhysicalWorkRecoveryTarget::Range(physical.coordinate()),
        completed_bytes: physical.completed_bytes(),
        backend_operation: physical.operation(),
        backend_role: MediaOperationRole::PositionedWrite,
        completion: PhysicalWorkCompletionPosture::Contradicted,
        publication_residue: if publication {
            PhysicalWorkPublicationResiduePosture::MayExist
        } else {
            PhysicalWorkPublicationResiduePosture::NotApplicable
        },
        recovery: PhysicalWorkRecoveryDisposition::InspectionRequired,
        cause: PhysicalWorkTerminalCause::CompletionContradictedAfterEffect,
    })
}

fn completion_posture(completion: PhysicalDispatchCompletion) -> PhysicalWorkCompletionPosture {
    if matches!(completion, PhysicalDispatchCompletion::Bound) {
        PhysicalWorkCompletionPosture::Bound
    } else {
        PhysicalWorkCompletionPosture::Contradicted
    }
}

fn indeterminate_publication_residue(
    dispatched: &DispatchedPhysicalWork,
) -> PhysicalWorkPublicationResiduePosture {
    if dispatched.intent().operation() == PhysicalWorkOperationFamily::ArtifactPublication {
        PhysicalWorkPublicationResiduePosture::MayExist
    } else {
        PhysicalWorkPublicationResiduePosture::NotApplicable
    }
}
