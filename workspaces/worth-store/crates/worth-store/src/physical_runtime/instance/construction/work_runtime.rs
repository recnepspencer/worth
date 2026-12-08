use std::sync::Arc;

use worth_store_physical_backend::QualifiedFilesystemMedia;

use crate::physical_runtime::record_serving::{RecordWorkAdmission, ServingHealth};
use crate::physical_runtime::runtime::PhysicalRuntimeCore;
use crate::physical_runtime::work::{
    PhysicalWorkAdmissionAuthority, PhysicalWorkSubmissionFoundation, PhysicalWorkSubmissionOwner,
};
use crate::physical_runtime::{
    PhysicalDurabilityObservation, PhysicalSignalProfileIdentity, PhysicalWorkProfileDeclaration,
};

use crate::physical_runtime::recovery::obligation_discharge::RecoveryObligationPlan;

use super::super::{
    PhysicalDispatchAdmissionOwner, PhysicalStoreWorkRuntime, PhysicalWorkExecutor,
    PhysicalWorkReadinessOwner, PhysicalWorkRuntimeConstructionFailure,
};

pub(super) struct PreparedPhysicalWorkRuntime {
    clock: worth_execution::MonotonicClock,
    record_work: Arc<RecordWorkAdmission>,
    dispatch: PhysicalDispatchAdmissionOwner,
    admission: PhysicalWorkAdmissionAuthority,
    submission: PhysicalWorkSubmissionOwner,
    readiness: PhysicalWorkReadinessOwner,
    health: ServingHealth,
    recovery: crate::physical_runtime::work::PhysicalEffectRecoveryInventory,
}

pub(super) struct InstalledPhysicalWorkRuntime {
    pub(super) runtime: Arc<PhysicalStoreWorkRuntime>,
    pub(super) record_work: Arc<RecordWorkAdmission>,
    pub(super) dispatch: PhysicalDispatchAdmissionOwner,
    pub(super) admission: PhysicalWorkAdmissionAuthority,
}

pub(super) fn prepare_work_runtime(
    media: &QualifiedFilesystemMedia,
    core: &PhysicalRuntimeCore,
    work_profile: PhysicalWorkProfileDeclaration,
    durability: PhysicalDurabilityObservation,
) -> Result<PreparedPhysicalWorkRuntime, PhysicalWorkRuntimeConstructionFailure> {
    let (record_work, work_profile) = RecordWorkAdmission::install(work_profile, durability)
        .map_err(PhysicalWorkRuntimeConstructionFailure::ProfileRejected)?;
    let work_capacity = work_profile.capacity();
    let recovery = PhysicalWorkExecutor::inspect_recovery(media, work_capacity.commands());
    let health = ServingHealth::new(recovery.requires_inspection());
    let lifecycle = core.lifecycle_generation();
    let readiness = PhysicalWorkReadinessOwner::install(work_profile);
    let submission = PhysicalWorkSubmissionOwner::new(PhysicalWorkSubmissionFoundation {
        store: media.store_identity(),
        runtime: core.runtime_identity(),
        generation: lifecycle,
        lifecycle: core.lifecycle_state(),
        lifecycle_phase: crate::physical_runtime::lifecycle::ObservedLifecyclePhase::RecordServing,
        signal_profile: readiness.profile(),
        bindings: readiness.bindings(),
    });
    let dispatch = PhysicalDispatchAdmissionOwner::new(media, work_capacity)
        .map_err(PhysicalWorkRuntimeConstructionFailure::BackendCapabilityRejected)?;
    let admission = PhysicalWorkAdmissionAuthority::from_qualified_instance(
        media,
        core.runtime_identity(),
        lifecycle,
    );
    Ok(PreparedPhysicalWorkRuntime {
        clock: core.clock().clone(),
        record_work: Arc::new(record_work),
        dispatch,
        admission,
        submission,
        readiness,
        health,
        recovery,
    })
}

impl PreparedPhysicalWorkRuntime {
    pub(super) fn plan_obligation_discharge(
        &mut self,
        selected_checkpoint: u64,
        arena_removal: Option<u64>,
    ) -> Result<RecoveryObligationPlan, crate::physical_runtime::RecoveryWorkReason> {
        let plan =
            RecoveryObligationPlan::admit(&self.recovery, selected_checkpoint, arena_removal)?;
        // The provisional runtime is private to recovery until the plan settles.
        self.recovery.clear_transferred_obligations();
        self.health = ServingHealth::new(false);
        Ok(plan)
    }

    pub(super) fn admit_publication_residue(
        &self,
        admission: super::retirement_residue::PublicationResidueAdmission,
    ) {
        if matches!(
            admission,
            super::retirement_residue::PublicationResidueAdmission::InspectionRequired
        ) {
            self.health.revoke();
        }
    }
    pub(super) fn signal_profile(&self) -> PhysicalSignalProfileIdentity {
        self.readiness.profile()
    }

    pub(super) fn install(self, media: QualifiedFilesystemMedia) -> InstalledPhysicalWorkRuntime {
        InstalledPhysicalWorkRuntime {
            runtime: PhysicalStoreWorkRuntime::new(
                self.clock,
                self.submission,
                self.readiness,
                PhysicalWorkExecutor::new(media, std::sync::Arc::clone(self.dispatch.executor())),
                self.health,
                self.recovery,
            ),
            record_work: self.record_work,
            dispatch: self.dispatch,
            admission: self.admission,
        }
    }
}
