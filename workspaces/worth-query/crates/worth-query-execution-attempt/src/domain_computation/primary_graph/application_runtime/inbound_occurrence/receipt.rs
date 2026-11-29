//! Envelope-bound accepted or terminal result for a transport custodian.

use sha2::{Digest, Sha256};

use crate::domain_computation::application_aftermath::{
    WorthQueryAcceptedInboundOccurrence, WorthQueryInboundOccurrenceClaims,
};

/// Owner-confirmed state safe for the transport custodian to acknowledge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryInboundReceiptPosture {
    AcceptedPending,
    AlreadyAccepted,
    Performed,
    AlreadyCompleted,
    /// The accepted callback was rejected before performing its completion.
    Rejected,
}

/// Retained work preventing an accepted occurrence from finishing now.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryInboundPendingReason {
    ExecutionRequest(crate::domain_computation::primary_graph::WorthQueryAdvancementDenial),
    PublicationAtCapacity,
    PublicationInProgress,
    RetainedUnpublished,
    SourceRevoked,
    OwnerRetryRequired,
    /// Accepted custody remains pending; the execution owner refused preparation.
    ExecutionDenied {
        stage: crate::domain_computation::primary_graph::WorthQueryApplicationCommitDenialStage,
        kind: crate::domain_computation::WorthQueryProviderSessionDenialKind,
    },
    /// Accepted custody remains pending after a preparation control stop.
    ExecutionControlStopped {
        stage: crate::domain_computation::primary_graph::WorthQueryApplicationCommitDenialStage,
        kind: crate::domain_computation::WorthQueryProviderSessionControlStopKind,
    },
    AllocationDenied {
        stage: crate::domain_computation::primary_graph::WorthQueryApplicationCommitDenialStage,
        kind: worth_execution::ExecutionAllocationDenialClass,
        requested_payload_bytes: Option<u64>,
    },
    StagingCardinalityOverflow,
    InputDirectoryAllocationDenied {
        requested_batches: usize,
    },
    TerminalCleanupUnavailable,
    RecoveryUnavailable,
    CorrelationConflict,
}

/// Exact envelope-bound result for Bank's private custody ACK signer. It does
/// not confer completion authority on the caller.
pub struct WorthQueryInboundReceipt {
    message_identity: [u8; 32],
    envelope_digest: [u8; 32],
    posture: WorthQueryInboundReceiptPosture,
    pending_reason: Option<WorthQueryInboundPendingReason>,
    requires_maintenance_cue: bool,
    preparation_denial:
        Option<std::sync::Arc<worth_runtime_world::facade::WorldNativePreparationDenial>>,
}

impl WorthQueryInboundReceipt {
    /// Exact refusal that left the actual durable open retained before Native effects.
    /// Diagnostic data grants neither publication nor retry authority.
    pub fn preparation_denial(
        &self,
    ) -> Option<&worth_runtime_world::facade::WorldNativePreparationDenial> {
        self.preparation_denial.as_deref()
    }

    pub const fn message_identity(&self) -> &[u8; 32] {
        &self.message_identity
    }

    pub const fn envelope_digest(&self) -> &[u8; 32] {
        &self.envelope_digest
    }

    pub const fn posture(&self) -> WorthQueryInboundReceiptPosture {
        self.posture
    }

    /// An envelope-bound decision when the installed callback reached a terminal rejection.
    pub fn rejection(
        &self,
    ) -> Option<super::receive_denial::WorthQueryInboundAuthenticatedPermanentDenial> {
        (self.posture == WorthQueryInboundReceiptPosture::Rejected).then(|| {
            super::receive_denial::WorthQueryInboundAuthenticatedPermanentDenial::rejected_receipt(
                self.message_identity,
                self.envelope_digest,
            )
        })
    }

    pub const fn pending_reason(&self) -> Option<WorthQueryInboundPendingReason> {
        self.pending_reason
    }

    /// An accepted custody entry can leave retained cleanup work even when
    /// its exact terminal is already known to the caller.
    pub const fn requires_maintenance_cue(&self) -> bool {
        self.requires_maintenance_cue
    }

    pub(crate) fn from_accepted(
        accepted: &WorthQueryAcceptedInboundOccurrence,
        envelope: &[u8],
        posture: WorthQueryInboundReceiptPosture,
    ) -> Self {
        Self {
            message_identity: accepted.claims().message_identity,
            envelope_digest: Sha256::digest(envelope).into(),
            posture,
            pending_reason: None,
            requires_maintenance_cue: true,
            preparation_denial: accepted.preparation_denial(),
        }
    }

    pub(crate) fn from_claims(
        claims: &WorthQueryInboundOccurrenceClaims,
        envelope: &[u8],
        posture: WorthQueryInboundReceiptPosture,
    ) -> Self {
        Self {
            message_identity: claims.message_identity,
            envelope_digest: Sha256::digest(envelope).into(),
            posture,
            pending_reason: None,
            requires_maintenance_cue: false,
            preparation_denial: None,
        }
    }

    pub(crate) fn pending(
        accepted: &WorthQueryAcceptedInboundOccurrence,
        envelope: &[u8],
        posture: WorthQueryInboundReceiptPosture,
        reason: WorthQueryInboundPendingReason,
    ) -> Self {
        let mut receipt = Self::from_accepted(accepted, envelope, posture);
        receipt.pending_reason = Some(reason);
        receipt
    }
}
