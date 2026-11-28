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
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeAsyncCompletionRejection {
    kind: BridgeAsyncCompletionRejectionKind,
    detail: Arc<str>,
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
            counters,
            digest: Arc::from(digest),
        }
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
