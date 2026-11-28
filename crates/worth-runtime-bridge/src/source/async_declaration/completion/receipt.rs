use crate::canonical_digest::canonical_digest;

use std::sync::Arc;

use crate::identity::{
    AsyncCompletionDenialReceiptIdentityTag, AsyncCompletionReceiptIdentityTag, BridgeIdentity,
};

use super::completion::{
    BridgeAsyncCompletionDenialIdentity, BridgeAsyncCompletionIdentity, BridgeAsyncCompletionState,
};

pub type BridgeAsyncCompletionReceiptIdentity = BridgeIdentity<AsyncCompletionReceiptIdentityTag>;
pub type BridgeAsyncDeniedCompletionReceiptIdentity =
    BridgeIdentity<AsyncCompletionDenialReceiptIdentityTag>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeAsyncCompletionReceipt {
    receipt_identity: BridgeAsyncCompletionReceiptIdentity,
    completion_identity: BridgeAsyncCompletionIdentity,
    state: BridgeAsyncCompletionState,
    canonical_basis: Arc<str>,
    digest: Arc<str>,
}

impl BridgeAsyncCompletionReceipt {
    pub(super) fn admitted(
        completion_identity: &BridgeAsyncCompletionIdentity,
        state: BridgeAsyncCompletionState,
        canonical_basis: Arc<str>,
    ) -> Self {
        let digest = canonical_digest(&canonical_basis);
        Self {
            receipt_identity: BridgeAsyncCompletionReceiptIdentity::admit_bridge_owned(
                digest.for_domain("bridge-async-completion-receipt-id"),
            ),
            completion_identity: completion_identity.clone(),
            state,
            canonical_basis,
            digest: Arc::from(digest.for_domain("bridge-async-completion-receipt")),
        }
    }

    pub fn receipt_identity(&self) -> &BridgeAsyncCompletionReceiptIdentity {
        &self.receipt_identity
    }

    pub fn completion_identity(&self) -> &str {
        self.completion_identity.as_str()
    }

    pub fn state(&self) -> BridgeAsyncCompletionState {
        self.state
    }

    pub fn canonical_basis(&self) -> &str {
        self.canonical_basis.as_ref()
    }

    pub fn digest(&self) -> &str {
        self.digest.as_ref()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeAsyncDeniedCompletionReceipt {
    receipt_identity: BridgeAsyncDeniedCompletionReceiptIdentity,
    denial_identity: BridgeAsyncCompletionDenialIdentity,
    state: BridgeAsyncCompletionState,
    canonical_basis: Arc<str>,
    digest: Arc<str>,
}

impl BridgeAsyncDeniedCompletionReceipt {
    pub(super) fn denied(
        denial_identity: &BridgeAsyncCompletionDenialIdentity,
        state: BridgeAsyncCompletionState,
        canonical_basis: Arc<str>,
    ) -> Self {
        let digest = canonical_digest(&canonical_basis);
        Self {
            receipt_identity: BridgeAsyncDeniedCompletionReceiptIdentity::admit_bridge_owned(
                digest.for_domain("bridge-async-denied-completion-receipt-id"),
            ),
            denial_identity: denial_identity.clone(),
            state,
            canonical_basis,
            digest: Arc::from(digest.for_domain("bridge-async-denied-completion-receipt")),
        }
    }

    pub fn receipt_identity(&self) -> &BridgeAsyncDeniedCompletionReceiptIdentity {
        &self.receipt_identity
    }

    pub fn denial_identity(&self) -> &str {
        self.denial_identity.as_str()
    }

    pub fn state(&self) -> BridgeAsyncCompletionState {
        self.state
    }

    pub fn canonical_basis(&self) -> &str {
        self.canonical_basis.as_ref()
    }

    pub fn digest(&self) -> &str {
        self.digest.as_ref()
    }
}
