use std::sync::{Arc, Weak};

use worth_proof::TransitionOutcome;

use crate::physical_runtime::instance::{PhysicalDispatchAdmissionOwner, PhysicalStoreWorkRuntime};
use crate::physical_runtime::record_serving::RecordWorkAdmission;
use crate::physical_runtime::work::{
    CompletedPhysicalWalReclamationAction, PhysicalWalReclamationScope,
    PhysicalWorkAdmissionAuthority,
};
use crate::physical_runtime::{
    PhysicalBackgroundFamily, PhysicalDispatchRoute, PhysicalExecutorCommand,
    PhysicalMutationWorkRequest, PhysicalWorkAdmission, PhysicalWorkExecution,
    PhysicalWorkSettlementEvidence,
};

pub(super) enum PhysicalWalReclamationActionFailure {
    RuntimeReleased,
    SubmissionDenied,
    SubmissionDeferred,
    SubmissionStale,
    SubmissionFailed,
    PreEffect,
    DispatchRefused,
    Command,
    MediaDeniedBeforeEffect,
    EffectRequiresInspection,
    StaleOrForeignSettlement,
}

#[derive(Clone)]
pub(super) struct PhysicalWalReclamationWorkPort {
    runtime: Weak<PhysicalStoreWorkRuntime>,
    execution: PhysicalWorkExecution,
    physical: PhysicalWorkAdmissionAuthority,
    dispatch: PhysicalDispatchAdmissionOwner,
    record: Arc<RecordWorkAdmission>,
}

impl PhysicalWalReclamationWorkPort {
    pub(super) fn new(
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
        }
    }

    pub(super) fn execute(
        &self,
        scope: PhysicalWalReclamationScope,
    ) -> Result<CompletedPhysicalWalReclamationAction, PhysicalWalReclamationActionFailure> {
        let command = self.prepare_command(scope)?;
        let outcome = self
            .execution
            .execute_physical_work(command)
            .map_err(|_| PhysicalWalReclamationActionFailure::PreEffect)?;
        match outcome.into_settled().into_evidence() {
            PhysicalWorkSettlementEvidence::WalReclamation { physical, .. }
                if physical.checkpoint() == scope.checkpoint()
                    && physical.segment() == scope.segment()
                    && physical.lsn_range() == scope.lsn_range()
                    && physical.byte_count() == scope.byte_count() =>
            {
                Ok(physical)
            }
            PhysicalWorkSettlementEvidence::NoEffect(_) => {
                Err(PhysicalWalReclamationActionFailure::MediaDeniedBeforeEffect)
            }
            PhysicalWorkSettlementEvidence::TerminalFailure(_) => {
                Err(PhysicalWalReclamationActionFailure::EffectRequiresInspection)
            }
            _ => Err(PhysicalWalReclamationActionFailure::StaleOrForeignSettlement),
        }
    }

    fn prepare_command(
        &self,
        scope: PhysicalWalReclamationScope,
    ) -> Result<PhysicalExecutorCommand, PhysicalWalReclamationActionFailure> {
        let runtime = self
            .runtime
            .upgrade()
            .ok_or(PhysicalWalReclamationActionFailure::RuntimeReleased)?;
        let request = PhysicalMutationWorkRequest::wal_reclamation(
            scope,
            self.record.wal_reclamation_basis(),
            self.record.security(),
        )
        .map_err(|_| PhysicalWalReclamationActionFailure::SubmissionDenied)?;
        let receipt = submit(&runtime, request)?;
        let admitted = PhysicalWorkAdmission::admit(
            &runtime.submission,
            receipt,
            &self.physical,
            &runtime.health,
        )
        .map_err(|_| PhysicalWalReclamationActionFailure::PreEffect)?;
        let ready = runtime
            .readiness
            .request(admitted)
            .map_err(|_| PhysicalWalReclamationActionFailure::PreEffect)?;
        PhysicalWorkAdmission::require_current(
            &runtime.submission,
            ready.intent(),
            &runtime.health,
        )
        .map_err(|_| PhysicalWalReclamationActionFailure::PreEffect)?;
        let route = PhysicalDispatchRoute::Background(PhysicalBackgroundFamily::WalReclamation);
        let work = self
            .dispatch
            .admit(ready, route)
            .map_err(|_| PhysicalWalReclamationActionFailure::DispatchRefused)?;
        PhysicalExecutorCommand::wal_reclamation(work)
            .map_err(|_| PhysicalWalReclamationActionFailure::Command)
    }
}

fn submit(
    runtime: &PhysicalStoreWorkRuntime,
    request: PhysicalMutationWorkRequest,
) -> Result<
    crate::physical_runtime::PhysicalWorkSubmissionReceipt,
    PhysicalWalReclamationActionFailure,
> {
    match runtime
        .submission
        .mutation_submission()
        .submit(request)
        .into_raw()
    {
        TransitionOutcome::Success(receipt) => Ok(receipt),
        TransitionOutcome::Denied(_) => Err(PhysicalWalReclamationActionFailure::SubmissionDenied),
        TransitionOutcome::Deferred(_) => {
            Err(PhysicalWalReclamationActionFailure::SubmissionDeferred)
        }
        TransitionOutcome::Stale(_) => Err(PhysicalWalReclamationActionFailure::SubmissionStale),
        TransitionOutcome::RebindRequired(rebind) => match rebind {},
        TransitionOutcome::Failed(_) => Err(PhysicalWalReclamationActionFailure::SubmissionFailed),
    }
}
