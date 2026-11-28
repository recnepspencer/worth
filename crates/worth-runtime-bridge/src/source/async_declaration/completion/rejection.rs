use std::sync::Arc;

use crate::canonical_digest::canonical_digest;

use super::BridgeAsyncCompletionCounters;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeAsyncCompletionRejectionKind {
    EnvelopeHandleMismatch,
    EnvelopeAttemptMismatch,
    PayloadContractDigestMismatch,
    FamilyKindMismatch,
    SignalRuntimeThreadAffinityViolation,
    SignalCompletionAdmissionUnavailable,
    ForeignOwnerObservationAuthority,
    SupersessionMismatch,
    RelationalBasisUnavailable,
    SupersededByRelationalCommit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeAsyncCompletionRejection {
    kind: BridgeAsyncCompletionRejectionKind,
    detail: Arc<str>,
    currency: Option<Arc<crate::facade::BridgeAsyncBasisCurrencyOutcome>>,
    counters: BridgeAsyncCompletionCounters,
    digest: Arc<str>,
}

impl BridgeAsyncCompletionRejection {
    pub(crate) fn new(
        kind: BridgeAsyncCompletionRejectionKind,
        detail: impl Into<Arc<str>>,
    ) -> Self {
        let detail = detail.into();
        let counters = match kind {
            BridgeAsyncCompletionRejectionKind::EnvelopeHandleMismatch
            | BridgeAsyncCompletionRejectionKind::EnvelopeAttemptMismatch
            | BridgeAsyncCompletionRejectionKind::PayloadContractDigestMismatch => {
                BridgeAsyncCompletionCounters::invalid_envelope()
            }
            _ => BridgeAsyncCompletionCounters::rejected(),
        };
        let canonical_basis = format!(
            "bridge-async-completion-rejection|kind={kind:?}|detail={}",
            detail.as_ref()
        );
        let digest =
            canonical_digest(&canonical_basis).for_domain("bridge-async-completion-rejection");
        Self {
            kind,
            detail,
            currency: None,
            counters,
            digest: Arc::from(digest),
        }
    }

    pub(crate) fn superseded(currency: crate::facade::BridgeAsyncBasisCurrencyOutcome) -> Self {
        let mut rejection = Self::new(
            BridgeAsyncCompletionRejectionKind::SupersededByRelationalCommit,
            format!("{currency:?}"),
        );
        rejection.currency = Some(Arc::new(currency));
        rejection
    }

    pub fn basis_currency(&self) -> Option<crate::facade::BridgeAsyncBasisCurrencyOutcome> {
        self.currency.as_deref().copied()
    }

    pub fn kind(&self) -> BridgeAsyncCompletionRejectionKind {
        self.kind
    }

    pub fn detail(&self) -> &str {
        self.detail.as_ref()
    }

    pub fn counters(&self) -> &BridgeAsyncCompletionCounters {
        &self.counters
    }

    pub fn digest(&self) -> &str {
        self.digest.as_ref()
    }
}
