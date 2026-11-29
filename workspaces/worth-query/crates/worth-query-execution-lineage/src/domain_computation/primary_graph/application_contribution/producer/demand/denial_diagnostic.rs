//! Diagnostic formatting for typed output-demand refusals.
use super::WorthQueryOutputDemandDenial;

impl WorthQueryOutputDemandDenial {
    /// Names the receiving boundary without replacing original kind or custody.
    pub fn with_subject(mut self, subject: impl Into<std::borrow::Cow<'static, str>>) -> Self {
        self.subject = subject.into();
        self
    }
}

worth_query_admission::query_denial_report!(WorthQueryOutputDemandDenial, denial => {
    use worth_query_admission::integration::denial_report::DenialDescription;
    if let Some(cause) = denial.authored_stage_cause() {
        return DenialDescription::forward(cause);
    }
    match denial.managed_index_denial() {
        Some(cause) => DenialDescription::forward(cause),
        None => DenialDescription::forward(denial.kind.as_ref()),
    }
}; denial => denial.authored_stage_cause().map(|cause| cause as &dyn std::error::Error)
    .or_else(|| denial.managed_index_denial().map(|cause| cause as &dyn std::error::Error))
    .or(Some(denial.kind.as_ref())));
