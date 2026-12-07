use worth_proof::TransitionOutcome;
use worth_store_physical_format::PhysicalArtifactReadRange;

use super::{CanonicalRecordReadPort, RecordReadPartition};
use crate::physical_runtime::{
    PhysicalBackgroundFamily, PhysicalDispatchRoute, PhysicalExecutorCommand,
    PhysicalReadWorkRequest, PhysicalWorkAdmission, PhysicalWorkScope,
    PhysicalWorkSettlementEvidence,
};

#[derive(Debug, Clone, Copy)]
pub enum PhysicalIntegrityScrubReadDeferral {
    RuntimeReleased,
    Submission,
    PreEffect(crate::physical_runtime::PhysicalWorkPreEffectDenial),
    Dispatch(crate::physical_runtime::PhysicalDispatchDenial),
    Command(crate::physical_runtime::PhysicalExecutorCommandDenial),
}

use PhysicalIntegrityScrubReadDeferral as ScrubReadDeferral;

impl CanonicalRecordReadPort {
    /// Acquires diagnostic bytes through the ordinary C5.1 submission, readiness,
    /// dispatch, C4, and settlement chain. It never obtains projection-failure
    /// authority: observed corruption is not a serving-state transition.
    pub(in crate::physical_runtime) fn inspect(
        &self,
        range: PhysicalArtifactReadRange,
        destination: Box<[u8]>,
    ) -> Result<PhysicalWorkSettlementEvidence, ScrubReadDeferral> {
        let runtime = self
            .runtime
            .upgrade()
            .ok_or(ScrubReadDeferral::RuntimeReleased)?;
        let request = PhysicalReadWorkRequest::new(
            PhysicalWorkScope::inspection(range),
            self.record.read_basis(RecordReadPartition::Artifact),
            self.record.security(),
        )
        .map_err(|_| ScrubReadDeferral::Submission)?;
        let receipt = match self.submission.submit(request).into_raw() {
            TransitionOutcome::Success(receipt) => receipt,
            _ => return Err(ScrubReadDeferral::Submission),
        };
        let (ready, _) =
            super::dispatch_preparation::admit_ready(&runtime, receipt, &self.physical).map_err(
                |failure| match failure.failure() {
                    super::CanonicalRecordReadFailure::PreEffect(cause) => {
                        ScrubReadDeferral::PreEffect(cause)
                    }
                    _ => ScrubReadDeferral::Submission,
                },
            )?;
        PhysicalWorkAdmission::require_current(
            &runtime.submission,
            ready.intent(),
            &runtime.health,
        )
        .map_err(ScrubReadDeferral::PreEffect)?;
        let route = PhysicalDispatchRoute::Background(PhysicalBackgroundFamily::Scrub);
        let work = self
            .dispatch
            .admit(ready, route)
            .map_err(ScrubReadDeferral::Dispatch)?;
        let command = PhysicalExecutorCommand::inspection(work, destination)
            .map_err(ScrubReadDeferral::Command)?;
        drop(runtime);
        self.execution
            .execute_physical_work(command)
            .map(|outcome| outcome.into_settled().into_evidence())
            .map_err(ScrubReadDeferral::PreEffect)
    }
}
