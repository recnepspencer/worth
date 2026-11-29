use super::WorthQueryRunningWorkflowRun;
use crate::domain_computation::{
    WorthQueryGraphProviderStepReport, WorthQueryProviderExecutionReleaseEvidence,
};

impl WorthQueryRunningWorkflowRun {
    pub(crate) fn interrupt_provider_step_call(&mut self) {
        self.affinity.provider_work_mut().interrupt_step_call();
    }

    pub(crate) fn record_provider_step_report(
        &mut self,
        report: &WorthQueryGraphProviderStepReport,
    ) {
        self.affinity.provider_work_mut().admit_step(report);
        self.affinity
            .provider_work_mut()
            .settle_artifacts(self.provider_artifact_occurrences.snapshot());
    }

    pub(crate) fn record_provider_execution_release(
        &mut self,
        evidence: &WorthQueryProviderExecutionReleaseEvidence,
    ) {
        self.affinity
            .provider_work_mut()
            .record_provider_execution_release(evidence);
    }
}
