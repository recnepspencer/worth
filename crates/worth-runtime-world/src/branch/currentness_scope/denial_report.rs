use std::{error::Error, fmt};

use worth_execution::report::{DenialClass, Disposition, ReportCode, Reportable, RetryHint};

use super::ProductBranchCurrentnessFailure;
use crate::branch::RuntimeWorldBranchAdmissionDenial;
use crate::lifecycle::RuntimeWorldServiceDenial;

/// Diagnostic reason a product head could not enter a guarded currentness
/// section. This value carries no caller argument or other live custody.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProductBranchCurrentnessDenial {
    AdmissionDenied(RuntimeWorldServiceDenial<RuntimeWorldBranchAdmissionDenial>),
    ExpectedHeadUnavailable,
}

impl<Argument> ProductBranchCurrentnessFailure<Argument> {
    /// Project the reason independently of the returned caller custody. This
    /// works even when the argument borrows data or must stay on its thread.
    pub fn diagnostic(&self) -> ProductBranchCurrentnessDenial {
        match self {
            Self::AdmissionDenied { denial, .. } => {
                ProductBranchCurrentnessDenial::AdmissionDenied(*denial)
            }
            Self::ExpectedHeadUnavailable(_) => {
                ProductBranchCurrentnessDenial::ExpectedHeadUnavailable
            }
        }
    }
}

impl<Argument> fmt::Debug for ProductBranchCurrentnessFailure<Argument> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("ProductBranchCurrentnessFailure")
            .field(&self.diagnostic())
            .finish()
    }
}

impl<Argument> fmt::Display for ProductBranchCurrentnessFailure<Argument> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.diagnostic().fmt(formatter)
    }
}

impl<Argument> Error for ProductBranchCurrentnessFailure<Argument> {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::AdmissionDenied { denial, .. } => Some(denial),
            Self::ExpectedHeadUnavailable(_) => None,
        }
    }
}

impl<Argument: Send + Sync + 'static> Reportable for ProductBranchCurrentnessFailure<Argument> {
    fn denial_class(&self) -> DenialClass {
        self.diagnostic().denial_class()
    }
    fn disposition(&self) -> Disposition {
        self.diagnostic().disposition()
    }
    fn report_code(&self) -> ReportCode {
        self.diagnostic().report_code()
    }
    fn diagnostic_summary(&self) -> &'static str {
        self.diagnostic().diagnostic_summary()
    }
}

use Disposition::Retry;
use RetryHint::WithFreshAuthority;

crate::denial_report::world_denial_report!(ProductBranchCurrentnessDenial, "branch_currentness", {
    Self::AdmissionDenied(denial) => (
        "admission_denied", "The World could not admit the expected product head.",
        (from denial)
    ),
    Self::ExpectedHeadUnavailable => (
        "expected_head_unavailable", "The expected product head is no longer current.",
        (Conflict, Retry(WithFreshAuthority))
    ),
});
