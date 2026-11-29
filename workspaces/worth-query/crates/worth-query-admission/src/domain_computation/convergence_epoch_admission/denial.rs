use std::sync::Arc;

use super::WorthQueryConvergenceAdmissionCounters;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryConvergenceAdmissionDenialKind {
    ForeignInstalledAuthorities,
    OperationEvidenceNotInstalled,
    AmbiguousWorkflowEvidence,
    ArtifactContractMismatch,
    NonIterativeContract,
    MissingCandidateSearch,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryConvergenceAdmissionDenial {
    kind: WorthQueryConvergenceAdmissionDenialKind,
    detail: Arc<str>,
    counters: WorthQueryConvergenceAdmissionCounters,
}

impl WorthQueryConvergenceAdmissionDenial {
    pub(super) fn new(
        kind: WorthQueryConvergenceAdmissionDenialKind,
        detail: impl Into<Arc<str>>,
        counters: WorthQueryConvergenceAdmissionCounters,
    ) -> Self {
        Self {
            kind,
            detail: detail.into(),
            counters,
        }
    }

    pub const fn kind(&self) -> WorthQueryConvergenceAdmissionDenialKind {
        self.kind
    }

    pub fn detail(&self) -> &str {
        &self.detail
    }

    pub const fn counters(&self) -> WorthQueryConvergenceAdmissionCounters {
        self.counters
    }
}

crate::query_denial_report!(WorthQueryConvergenceAdmissionDenial, denial => {
    use WorthQueryConvergenceAdmissionDenialKind as Kind;
    use crate::query_denial_description as describe;
    match denial.kind() {
        Kind::ForeignInstalledAuthorities | Kind::AmbiguousWorkflowEvidence | Kind::ArtifactContractMismatch =>
            describe!("query.admission.convergence_admission", Conflict, "Convergence admission authority or evidence did not match."),
        Kind::OperationEvidenceNotInstalled =>
            describe!("query.admission.convergence_admission", NotFound, "Convergence operation evidence is not installed."),
        Kind::MissingCandidateSearch =>
            describe!("query.admission.convergence_admission", Unavailable, "Convergence candidate search is unavailable."),
        Kind::NonIterativeContract =>
            describe!("query.admission.convergence_admission", InvalidInput, "Convergence admission requires an iterative contract."),
    }
});

impl std::error::Error for WorthQueryConvergenceAdmissionDenial {}
