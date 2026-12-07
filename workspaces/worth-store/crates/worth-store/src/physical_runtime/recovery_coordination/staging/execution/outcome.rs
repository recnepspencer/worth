use crate::physical_runtime::{PhysicalWorkCompletionPosture, PhysicalWorkPreEffectDenial};

use super::super::{
    PhysicalRecoveryStagingCommandDenial, PhysicalRecoveryStagingCommandDenialKind,
    PhysicalRecoveryStagingCommandOutcome, PhysicalRecoveryStagingCommandStage,
    PhysicalRecoveryStagingMaterialization,
};

pub(super) fn denied(
    stage: PhysicalRecoveryStagingCommandStage,
    denial: PhysicalRecoveryStagingCommandDenialKind,
    materialization: Option<PhysicalRecoveryStagingMaterialization>,
    completion: Option<PhysicalWorkCompletionPosture>,
) -> PhysicalRecoveryStagingCommandOutcome {
    PhysicalRecoveryStagingCommandOutcome::DeniedBeforeEffect(
        PhysicalRecoveryStagingCommandDenial::new(stage, denial, materialization, completion),
    )
}

pub(super) fn attach_materialization(
    outcome: PhysicalRecoveryStagingCommandOutcome,
    materialization: PhysicalRecoveryStagingMaterialization,
) -> PhysicalRecoveryStagingCommandOutcome {
    match outcome {
        PhysicalRecoveryStagingCommandOutcome::DeniedBeforeEffect(denial) => denied(
            denial.stage(),
            denial.denial(),
            Some(materialization),
            denial.completion_posture(),
        ),
        other => other,
    }
}

pub(super) fn pre_effect(
    stage: PhysicalRecoveryStagingCommandStage,
    denial: PhysicalWorkPreEffectDenial,
) -> PhysicalRecoveryStagingCommandOutcome {
    denied(
        stage,
        PhysicalRecoveryStagingCommandDenialKind::PreEffect(denial),
        None,
        None,
    )
}
