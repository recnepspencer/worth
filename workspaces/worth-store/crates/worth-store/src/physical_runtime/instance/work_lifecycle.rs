use std::sync::{Arc, Weak};

use crate::physical_runtime::{
    work::PhysicalWorkAdmissionAuthority, AdmittedPhysicalWork, PhysicalEffectObligation,
    PhysicalMutationSubmission, PhysicalReadSubmission, PhysicalWorkAdmission,
    PhysicalWorkCancellationFailure, PhysicalWorkConsumerHandle, PhysicalWorkObservation,
    PhysicalWorkPreEffectDenial, PhysicalWorkSubmissionReceipt, ReadyPhysicalWork,
};

use super::PhysicalStoreWorkRuntime;

/// Cloneable access to one Store instance's canonical physical-work lifecycle.
///
/// It owns no effect authority. Every transition upgrades the one runtime
/// owner and rechecks its admission/health fence.
#[derive(Clone)]
pub(in crate::physical_runtime) struct PhysicalWorkLifecycle {
    read_submission: PhysicalReadSubmission,
    mutation_submission: PhysicalMutationSubmission,
    observation: PhysicalWorkObservation,
    admission: PhysicalWorkAdmissionAuthority,
    runtime: Weak<PhysicalStoreWorkRuntime>,
}

impl PhysicalWorkLifecycle {
    pub(in crate::physical_runtime) fn new(
        runtime: &Arc<PhysicalStoreWorkRuntime>,
        admission: PhysicalWorkAdmissionAuthority,
    ) -> Self {
        Self {
            read_submission: runtime.submission.read_submission(),
            mutation_submission: runtime.submission.mutation_submission(),
            observation: runtime.submission.observation(),
            admission,
            runtime: Arc::downgrade(runtime),
        }
    }

    pub(in crate::physical_runtime) fn read_submission(&self) -> PhysicalReadSubmission {
        self.read_submission.clone()
    }

    pub(in crate::physical_runtime) fn mutation_submission(&self) -> PhysicalMutationSubmission {
        self.mutation_submission.clone()
    }

    pub(in crate::physical_runtime) fn observation(&self) -> PhysicalWorkObservation {
        self.observation.clone()
    }

    pub(in crate::physical_runtime) fn admit(
        &self,
        receipt: PhysicalWorkSubmissionReceipt,
    ) -> Result<AdmittedPhysicalWork, PhysicalWorkPreEffectDenial> {
        let runtime = self.runtime()?;
        PhysicalWorkAdmission::admit(
            &runtime.submission,
            receipt,
            &self.admission,
            &runtime.health,
        )
    }

    /// Mints readiness for admitted work synchronously. Readiness is never
    /// blocked: work is either ready now or refused before any effect.
    pub(in crate::physical_runtime) fn request(
        &self,
        admitted: AdmittedPhysicalWork,
    ) -> Result<ReadyPhysicalWork, PhysicalWorkPreEffectDenial> {
        let runtime = self.runtime()?;
        PhysicalWorkAdmission::require_current(
            &runtime.submission,
            admitted.intent(),
            &runtime.health,
        )?;
        runtime.readiness.request(admitted)
    }

    /// Cancels the consumer's work. Undispatched work is withdrawn before
    /// effects; dispatched work still owes its settlement.
    pub(in crate::physical_runtime) fn cancel(
        &self,
        consumer: PhysicalWorkConsumerHandle,
    ) -> Result<PhysicalEffectObligation, PhysicalWorkCancellationFailure> {
        let runtime = self
            .runtime
            .upgrade()
            .ok_or(PhysicalWorkCancellationFailure::RuntimeReleased)?;
        if runtime
            .submission
            .cancel_before_dispatch(consumer.identity())
        {
            return Ok(PhysicalEffectObligation::NotDispatched);
        }
        let _ = runtime
            .submission
            .mark_consumer_cancelled(consumer.identity());
        Ok(PhysicalEffectObligation::SettlementContinues)
    }

    fn runtime(&self) -> Result<Arc<PhysicalStoreWorkRuntime>, PhysicalWorkPreEffectDenial> {
        self.runtime
            .upgrade()
            .ok_or(PhysicalWorkPreEffectDenial::AdmissionStopped)
    }
}
