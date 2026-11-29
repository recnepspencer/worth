#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryDomainEvidenceAdmissionDenialKind {
    StaleExecutionBinding,
    MissingRequiredMaterial,
    UndeclaredMaterial,
    MissingRequiredCounter,
    UndeclaredCounter,
    DuplicateCounter,
    CounterMovedBackward,
    CounterAggregateMismatch,
    ProviderCertificationMissing,
    MissingDecisionSummary,
    UndeclaredDecisionSummary,
    DuplicateDecisionSummary,
    InvalidDecisionSummary,
    DecisionSidecarMismatch,
    MissingCandidateSearchSummary,
    UnexpectedCandidateSearchSummary,
    CandidateSearchOverclaim,
    CandidateSidecarMismatch,
    MissingTransformationSummary,
    UnexpectedTransformationSummary,
    TransformationSummaryMismatch,
    TransformationSidecarMismatch,
    InvalidPortableValue,
    LedgerRegression,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryDomainEvidenceAdmissionDenial {
    kind: WorthQueryDomainEvidenceAdmissionDenialKind,
    subject: String,
}

impl WorthQueryDomainEvidenceAdmissionDenial {
    pub(super) fn new(
        kind: WorthQueryDomainEvidenceAdmissionDenialKind,
        subject: impl Into<String>,
    ) -> Self {
        Self {
            kind,
            subject: subject.into(),
        }
    }

    pub const fn kind(&self) -> WorthQueryDomainEvidenceAdmissionDenialKind {
        self.kind
    }

    pub fn subject(&self) -> &str {
        &self.subject
    }
}

worth_query_admission::query_denial_report!(WorthQueryDomainEvidenceAdmissionDenial, forwarding kind);
worth_query_admission::query_denial_report!(
    WorthQueryDomainEvidenceAdmissionDenialKind, "query.domain.evidence_admission", "The domain evidence could not be admitted.",
    match {
        Self::StaleExecutionBinding => (Conflict, worth_execution::report::Disposition::Retry(worth_execution::report::RetryHint::WithFreshAuthority)),
        Self::ProviderCertificationMissing => (Authorization),
        Self::CounterMovedBackward | Self::CounterAggregateMismatch | Self::DecisionSidecarMismatch |
        Self::CandidateSearchOverclaim | Self::CandidateSidecarMismatch | Self::TransformationSummaryMismatch |
        Self::TransformationSidecarMismatch | Self::LedgerRegression => (Invariant),
        _ => (InvalidInput),
    }
);
