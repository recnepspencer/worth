use super::ServingPhysicalRuntime;

mod batch_execution;
#[cfg(feature = "certification-test-authority")]
mod certification_cross_settlement;
mod execution;
mod settlement_revocation;

impl ServingPhysicalRuntime {
    fn physical_work_lifecycle(&self) -> &crate::physical_runtime::instance::PhysicalWorkLifecycle {
        &self.observations.work_lifecycle
    }

    pub fn physical_signal_profile_identity(
        &self,
    ) -> crate::physical_runtime::PhysicalSignalProfileIdentity {
        self.observations.signal_bindings.profile()
    }

    pub fn physical_signal_aspect_binding_observations(
        &self,
    ) -> Box<[crate::physical_runtime::PhysicalSignalAspectBindingObservation]> {
        self.observations.signal_bindings.observations()
    }

    pub fn physical_read_submission(&self) -> crate::physical_runtime::PhysicalReadSubmission {
        self.physical_work_lifecycle().read_submission()
    }

    pub fn physical_mutation_submission(
        &self,
    ) -> crate::physical_runtime::PhysicalMutationSubmission {
        self.physical_work_lifecycle().mutation_submission()
    }

    pub fn physical_work_observer(&self) -> crate::physical_runtime::PhysicalWorkObservation {
        self.physical_work_lifecycle().observation()
    }

    pub fn physical_work_counters(&self) -> crate::physical_runtime::PhysicalWorkCounterSnapshot {
        self.admit_parts().map_or_else(
            |_| Default::default(),
            |parts| parts.work_runtime.submission.counters(),
        )
    }

    pub fn admit_physical_work(
        &self,
        receipt: crate::physical_runtime::PhysicalWorkSubmissionReceipt,
    ) -> Result<
        crate::physical_runtime::AdmittedPhysicalWork,
        crate::physical_runtime::PhysicalWorkPreEffectDenial,
    > {
        let _operation = self
            .fence
            .enter_op()
            .map_err(|_| crate::physical_runtime::PhysicalWorkPreEffectDenial::AdmissionStopped)?;
        self.physical_work_lifecycle().admit(receipt)
    }

    pub fn request_physical_work(
        &self,
        admitted: crate::physical_runtime::AdmittedPhysicalWork,
    ) -> Result<
        crate::physical_runtime::ReadyPhysicalWork,
        crate::physical_runtime::PhysicalWorkPreEffectDenial,
    > {
        let _operation = self
            .fence
            .enter_op()
            .map_err(|_| crate::physical_runtime::PhysicalWorkPreEffectDenial::AdmissionStopped)?;
        self.physical_work_lifecycle().request(admitted)
    }

    /// Dispatches ready work onto `route` after rechecking that its
    /// submission and the serving health are still current.
    pub fn admit_physical_dispatch(
        &self,
        ready: crate::physical_runtime::ReadyPhysicalWork,
        route: crate::physical_runtime::PhysicalDispatchRoute,
    ) -> Result<
        crate::physical_runtime::ResourceAdmittedPhysicalWork,
        crate::physical_runtime::PhysicalDispatchDenial,
    > {
        let parts = self.admit_parts().map_err(|_| {
            crate::physical_runtime::PhysicalDispatchDenial::PreEffect(
                crate::physical_runtime::PhysicalWorkPreEffectDenial::AdmissionStopped,
            )
        })?;
        crate::physical_runtime::PhysicalWorkAdmission::require_current(
            &parts.work_runtime.submission,
            ready.intent(),
            &parts.work_runtime.health,
        )
        .map_err(crate::physical_runtime::PhysicalDispatchDenial::PreEffect)?;
        parts.dispatch_admission.admit(ready, route)
    }

    pub fn execute_physical_work(
        &self,
        command: crate::physical_runtime::PhysicalExecutorCommand,
    ) -> Result<
        crate::physical_runtime::PhysicalWorkExecutionOutcome,
        crate::physical_runtime::PhysicalWorkPreEffectDenial,
    > {
        self.physical_work_execution()
            .execute_physical_work(command)
    }

    pub fn physical_work_execution(&self) -> crate::physical_runtime::PhysicalWorkExecution {
        self.observations.execution.clone().fenced(&self.fence)
    }

    pub fn physical_recovery_obligations(
        &self,
    ) -> &[crate::physical_runtime::PhysicalWorkRecoveryLocator] {
        self.observations.recovery.obligations()
    }

    pub fn physical_recovery_evidence_damaged(&self) -> bool {
        self.observations.recovery.evidence_damaged()
    }

    pub fn physical_recovery_admission_observations(
        &self,
    ) -> &[crate::physical_runtime::PhysicalWorkRecoveryAdmissionObservation] {
        self.observations.recovery.admission_observations()
    }

    pub fn physical_recovery_admission_counters(
        &self,
    ) -> crate::physical_runtime::PhysicalWorkRecoveryAdmissionCounters {
        self.observations.recovery.admission_counters()
    }

    pub fn cancel_physical_work(
        &self,
        consumer: crate::physical_runtime::PhysicalWorkConsumerHandle,
    ) -> Result<
        crate::physical_runtime::PhysicalEffectObligation,
        crate::physical_runtime::PhysicalWorkCancellationFailure,
    > {
        let _operation = self.fence.enter_op().map_err(|_| {
            crate::physical_runtime::PhysicalWorkCancellationFailure::RuntimeReleased
        })?;
        self.physical_work_lifecycle().cancel(consumer)
    }

    /// Returns `(live_bindings, current_generation_bindings)` held against the
    /// policy's live-binding limit.
    pub fn idempotency_binding_counts(&self) -> (u64, u64) {
        let Ok(parts) = self.admit_parts() else {
            return (0, 0);
        };
        let (live, current) = parts.durability.idempotency_binding_counts();
        (
            u64::try_from(live).unwrap_or(u64::MAX),
            u64::try_from(current).unwrap_or(u64::MAX),
        )
    }

    /// True when closed WAL segments can be reclaimed by a physical checkpoint
    /// and retained publication growth has reached half its physical ceiling.
    pub fn physical_retention_checkpoint_due(&self) -> bool {
        self.admit_parts()
            .is_ok_and(|parts| parts.publication.retention_checkpoint_due())
    }
}
