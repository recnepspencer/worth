use crate::physical_runtime::recovery_coordination::{
    CompletedPhysicalRecoveryPublicationCandidate,
    PhysicalRecoveryPublicationCandidateMaterialization,
};
use crate::physical_runtime::PhysicalWorkCompletionPosture;

use super::super::super::super::{
    PhysicalRecoveryPublicationCommandDenial, PhysicalRecoveryPublicationCommandDenialKind,
    PhysicalRecoveryPublicationCommandOutcome, PhysicalRecoveryPublicationCommandStage,
};

pub(super) fn denied(
    stage: PhysicalRecoveryPublicationCommandStage,
    completed: Vec<CompletedPhysicalRecoveryPublicationCandidate>,
    materialization: PhysicalRecoveryPublicationCandidateMaterialization,
    completion: Option<PhysicalWorkCompletionPosture>,
) -> PhysicalRecoveryPublicationCommandOutcome {
    PhysicalRecoveryPublicationCommandOutcome::DeniedBeforeEffect(
        PhysicalRecoveryPublicationCommandDenial::new(
            stage,
            PhysicalRecoveryPublicationCommandDenialKind::Submission,
            completed.into_boxed_slice(),
            Some(materialization),
            None,
            completion,
        ),
    )
}

pub(super) fn attach_materialization(
    outcome: PhysicalRecoveryPublicationCommandOutcome,
    completed: Vec<CompletedPhysicalRecoveryPublicationCandidate>,
    materialization: PhysicalRecoveryPublicationCandidateMaterialization,
) -> PhysicalRecoveryPublicationCommandOutcome {
    match outcome {
        PhysicalRecoveryPublicationCommandOutcome::DeniedBeforeEffect(denial) => {
            PhysicalRecoveryPublicationCommandOutcome::DeniedBeforeEffect(
                PhysicalRecoveryPublicationCommandDenial::new(
                    denial.stage(),
                    denial.denial(),
                    completed.into_boxed_slice(),
                    Some(materialization),
                    None,
                    denial.completion_posture(),
                ),
            )
        }
        other => other,
    }
}
