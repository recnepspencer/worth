use crate::canonical_digest::canonical_digest;

use std::sync::Arc;

use crate::identity::{
    AsyncForwardCausalityIdentityTag, AsyncForwardCausalityReceiptIdentityTag, BridgeIdentity,
};

use super::class::BridgeAsyncForwardCausalityClass;

pub type BridgeAsyncForwardCausalityIdentity = BridgeIdentity<AsyncForwardCausalityIdentityTag>;
pub type BridgeAsyncForwardCausalityReceiptIdentity =
    BridgeIdentity<AsyncForwardCausalityReceiptIdentityTag>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeAsyncForwardCausalityReceipt {
    receipt_identity: BridgeAsyncForwardCausalityReceiptIdentity,
    causality_identity: BridgeAsyncForwardCausalityIdentity,
    class: BridgeAsyncForwardCausalityClass,
    canonical_basis: Arc<str>,
    digest: Arc<str>,
}

impl BridgeAsyncForwardCausalityReceipt {
    pub(crate) fn new(
        causality_identity: &BridgeAsyncForwardCausalityIdentity,
        class: BridgeAsyncForwardCausalityClass,
        canonical_basis: Arc<str>,
    ) -> Self {
        let digest = canonical_digest(&canonical_basis);
        Self {
            receipt_identity: BridgeAsyncForwardCausalityReceiptIdentity::admit_bridge_owned(
                digest.for_domain("bridge-async-forward-causality-receipt-id"),
            ),
            causality_identity: causality_identity.clone(),
            class,
            canonical_basis,
            digest: Arc::from(digest.for_domain("bridge-async-forward-causality-receipt")),
        }
    }

    pub fn receipt_identity(&self) -> &BridgeAsyncForwardCausalityReceiptIdentity {
        &self.receipt_identity
    }

    pub fn causality_identity(&self) -> &str {
        self.causality_identity.as_str()
    }

    pub fn class(&self) -> BridgeAsyncForwardCausalityClass {
        self.class
    }

    pub fn canonical_basis(&self) -> &str {
        self.canonical_basis.as_ref()
    }

    pub fn digest(&self) -> &str {
        self.digest.as_ref()
    }
}
