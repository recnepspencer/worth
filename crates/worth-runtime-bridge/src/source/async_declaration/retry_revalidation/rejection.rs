#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeAsyncForwardCausalityRejectionKind {
    RetryAdmissionMissing,
    RetryScheduleMissing,
    TimeoutEvidenceMissing,
    RevalidationAdmissionMissing,
    PriorAndNewerDeclarationMismatch,
    PriorAndNewerLoweringMismatch,
    PriorAndNewerSignalHandleMismatch,
    SignalRuntimeIdentityMismatch,
    StaleSignalGenerationRejected,
    BasisDriftRequiredForRevalidation,
    BasisDriftForbiddenForRetry,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeAsyncForwardCausalityRejection {
    kind: BridgeAsyncForwardCausalityRejectionKind,
    detail: String,
}

impl BridgeAsyncForwardCausalityRejection {
    pub(crate) fn new(
        kind: BridgeAsyncForwardCausalityRejectionKind,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            kind,
            detail: detail.into(),
        }
    }

    pub fn kind(&self) -> BridgeAsyncForwardCausalityRejectionKind {
        self.kind
    }

    pub fn detail(&self) -> &str {
        &self.detail
    }
}

pub(crate) fn rejected(
    kind: BridgeAsyncForwardCausalityRejectionKind,
    detail: impl Into<String>,
) -> BridgeAsyncForwardCausalityRejection {
    BridgeAsyncForwardCausalityRejection::new(kind, detail)
}
