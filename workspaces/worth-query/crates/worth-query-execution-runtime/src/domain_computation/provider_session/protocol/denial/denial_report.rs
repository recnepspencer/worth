use super::*;

worth_query_admission::query_denial_report!(WorthQueryProviderSessionFailure, denial => {
    use worth_execution::report::{Disposition, Reportable};
    use worth_query_admission::integration::denial_report::DenialDescription;
    let cause = &denial.kind;
    let disposition = match denial.recovery_posture {
        WorthQueryProviderSessionRecoveryPosture::Closed => cause.disposition(),
        WorthQueryProviderSessionRecoveryPosture::RecoveryRequired => Disposition::Escalate,
    };
    DenialDescription::from_cause(
        cause.report_code(),
        cause.diagnostic_summary(),
        cause,
    ).with_disposition(disposition)
});

impl std::error::Error for WorthQueryProviderSessionFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        use std::error::Error;
        self.native_preparation
            .as_deref()
            .map(|cause| cause as &dyn Error)
            .or_else(|| {
                self.candidate_support
                    .as_deref()
                    .map(|cause| cause as &dyn Error)
            })
            .or_else(|| {
                self.relation_preimage
                    .as_deref()
                    .map(|cause| cause as &dyn Error)
            })
            .or_else(|| self.preimage.as_ref().map(|cause| cause as &dyn Error))
            .or_else(|| self.managed_index.as_ref().map(|cause| cause as &dyn Error))
            .or_else(|| self.allocation.as_ref().map(|cause| cause as &dyn Error))
            .or_else(|| {
                self.output_verification_capacity
                    .as_ref()
                    .map(|cause| cause as &dyn Error)
            })
            .or_else(|| Some(&self.kind as &dyn Error).filter(|cause| cause.source().is_some()))
    }
}
