//! Checkpoint actions lowered through the canonical Store work runtime.

use std::sync::{Arc, Weak};

use worth_proof::TransitionOutcome;

use super::yieldpoint::PhysicalCheckpointYieldpointOwner;
use crate::physical_runtime::instance::{PhysicalDispatchAdmissionOwner, PhysicalStoreWorkRuntime};
use crate::physical_runtime::record_serving::RecordWorkAdmission;
use crate::physical_runtime::work::{
    CompletedPhysicalCheckpointAction, PhysicalCheckpointCommandPayload,
    PhysicalCheckpointRecoveryAction, PhysicalCheckpointWorkAction, PhysicalCheckpointWorkScope,
    PhysicalWorkAdmissionAuthority,
};
use crate::physical_runtime::{
    PhysicalBackgroundFamily, PhysicalDispatchRoute, PhysicalExecutorCommand,
    PhysicalMutationWorkRequest, PhysicalWorkAdmission, PhysicalWorkExecution,
    PhysicalWorkSettlementEvidence,
};

pub(in crate::physical_runtime) enum PhysicalCheckpointActionFailure {
    RuntimeReleased,
    SubmissionDenied,
    SubmissionDeferred,
    SubmissionStale,
    SubmissionFailed,
    PreEffect,
    /// A certification fault refused admission before dispatch.
    #[cfg(feature = "certification-test-authority")]
    AdmissionUnavailable,
    DispatchRefused,
    Command,
    MediaDeniedBeforeEffect(worth_store_physical_backend::ArtifactTreeFailure),
    EffectRequiresInspection,
    StaleOrForeignSettlement,
}

#[derive(Clone)]
pub(in crate::physical_runtime) struct PhysicalCheckpointWorkPort {
    runtime: Weak<PhysicalStoreWorkRuntime>,
    execution: PhysicalWorkExecution,
    physical: PhysicalWorkAdmissionAuthority,
    dispatch: PhysicalDispatchAdmissionOwner,
    record: Arc<RecordWorkAdmission>,
    yieldpoints: Arc<PhysicalCheckpointYieldpointOwner>,
    #[cfg(feature = "certification-test-authority")]
    fail_next_admission: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl PhysicalCheckpointWorkPort {
    pub(in crate::physical_runtime) fn new(
        runtime: &Arc<PhysicalStoreWorkRuntime>,
        generation: crate::physical_runtime::LifecycleGeneration,
        physical: PhysicalWorkAdmissionAuthority,
        dispatch: PhysicalDispatchAdmissionOwner,
        record: Arc<RecordWorkAdmission>,
    ) -> Self {
        Self {
            runtime: Arc::downgrade(runtime),
            execution: PhysicalStoreWorkRuntime::execution(runtime, generation),
            physical,
            dispatch,
            record,
            yieldpoints: PhysicalCheckpointYieldpointOwner::new(),
            #[cfg(feature = "certification-test-authority")]
            fail_next_admission: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        }
    }

    #[cfg(feature = "certification-test-authority")]
    pub(in crate::physical_runtime) fn fail_next_admission(&self) {
        self.fail_next_admission
            .store(true, std::sync::atomic::Ordering::Release);
    }

    pub(in crate::physical_runtime) fn yieldpoints(
        &self,
    ) -> Arc<PhysicalCheckpointYieldpointOwner> {
        Arc::clone(&self.yieldpoints)
    }

    pub(in crate::physical_runtime) fn pause_after(
        &self,
        step: super::yieldpoint::PhysicalCheckpointStep,
    ) {
        self.yieldpoints.pause_after_step(step);
    }

    pub(in crate::physical_runtime) fn execute(
        &self,
        checkpoint: worth_store_physical_format::PhysicalCheckpointIdentity,
        action: PhysicalCheckpointWorkAction,
        payload: Option<PhysicalCheckpointCommandPayload>,
    ) -> Result<CompletedPhysicalCheckpointAction, PhysicalCheckpointActionFailure> {
        let command = self.prepare_command(checkpoint, action, payload)?;
        let outcome = self
            .execution
            .execute_physical_work(command)
            .map_err(|_denial| PhysicalCheckpointActionFailure::PreEffect)?;
        let settled = match outcome.into_settled().into_evidence() {
            PhysicalWorkSettlementEvidence::Checkpoint { physical, .. }
                if physical.action() == PhysicalCheckpointRecoveryAction::from(action) =>
            {
                Ok(physical)
            }
            PhysicalWorkSettlementEvidence::NoEffect(evidence) => Err(
                PhysicalCheckpointActionFailure::MediaDeniedBeforeEffect(evidence.failure()),
            ),
            PhysicalWorkSettlementEvidence::TerminalFailure(_) => {
                Err(PhysicalCheckpointActionFailure::EffectRequiresInspection)
            }
            _ => Err(PhysicalCheckpointActionFailure::StaleOrForeignSettlement),
        }?;
        self.yieldpoints.pause_after(action);
        Ok(settled)
    }

    fn prepare_command(
        &self,
        checkpoint: worth_store_physical_format::PhysicalCheckpointIdentity,
        action: PhysicalCheckpointWorkAction,
        payload: Option<PhysicalCheckpointCommandPayload>,
    ) -> Result<PhysicalExecutorCommand, PhysicalCheckpointActionFailure> {
        let runtime = self
            .runtime
            .upgrade()
            .ok_or(PhysicalCheckpointActionFailure::RuntimeReleased)?;
        let scope = PhysicalCheckpointWorkScope::new(checkpoint, action)
            .expect("checkpoint action constructors admit nonempty write intervals");
        let request = PhysicalMutationWorkRequest::checkpoint_capture(
            scope,
            self.record.checkpoint_capture_basis(),
            self.record.security(),
        )
        .map_err(|_denial| PhysicalCheckpointActionFailure::SubmissionDenied)?;
        let receipt = submit(&runtime, request)?;
        let admitted = PhysicalWorkAdmission::admit(
            &runtime.submission,
            receipt,
            &self.physical,
            &runtime.health,
        )
        .map_err(|_denial| PhysicalCheckpointActionFailure::PreEffect)?;
        let ready = runtime
            .readiness
            .request(admitted)
            .map_err(|_denial| PhysicalCheckpointActionFailure::PreEffect)?;
        #[cfg(feature = "certification-test-authority")]
        if self
            .fail_next_admission
            .swap(false, std::sync::atomic::Ordering::AcqRel)
        {
            return Err(PhysicalCheckpointActionFailure::AdmissionUnavailable);
        }
        PhysicalWorkAdmission::require_current(
            &runtime.submission,
            ready.intent(),
            &runtime.health,
        )
        .map_err(|_denial| PhysicalCheckpointActionFailure::PreEffect)?;
        let route = PhysicalDispatchRoute::Background(PhysicalBackgroundFamily::Checkpoint);
        let work = self
            .dispatch
            .admit(ready, route)
            .map_err(|_denial| PhysicalCheckpointActionFailure::DispatchRefused)?;
        PhysicalExecutorCommand::checkpoint(work, payload)
            .map_err(|_denial| PhysicalCheckpointActionFailure::Command)
    }
}

fn submit(
    runtime: &PhysicalStoreWorkRuntime,
    request: PhysicalMutationWorkRequest,
) -> Result<crate::physical_runtime::PhysicalWorkSubmissionReceipt, PhysicalCheckpointActionFailure>
{
    match runtime
        .submission
        .mutation_submission()
        .submit(request)
        .into_raw()
    {
        TransitionOutcome::Success(receipt) => Ok(receipt),
        TransitionOutcome::Denied(_) => Err(PhysicalCheckpointActionFailure::SubmissionDenied),
        TransitionOutcome::Deferred(_) => Err(PhysicalCheckpointActionFailure::SubmissionDeferred),
        TransitionOutcome::Stale(_) => Err(PhysicalCheckpointActionFailure::SubmissionStale),
        TransitionOutcome::RebindRequired(rebind) => match rebind {},
        TransitionOutcome::Failed(_) => Err(PhysicalCheckpointActionFailure::SubmissionFailed),
    }
}
