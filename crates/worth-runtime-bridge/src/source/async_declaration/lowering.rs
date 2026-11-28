mod storage;

use std::sync::Arc;
use worth_signal::facade::{LoweredResourceDescriptor, ResourceNodeId};

use crate::canonical_digest::canonical_digest;
use crate::identity::{
    AsyncSourceDeclarationIdentityTag, AsyncSourceLoweringIdentityTag, BridgeIdentity,
};

use storage::LoweringBodyStorage;
pub(crate) use storage::OriginalLoweringStorage;

pub type BridgeAsyncSourceDeclarationIdentity = BridgeIdentity<AsyncSourceDeclarationIdentityTag>;
pub type BridgeAsyncSourceLoweringIdentity = BridgeIdentity<AsyncSourceLoweringIdentityTag>;

/// The source identity and the descriptor admitted by its Signal owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoweredBridgeAsyncSourceDeclaration {
    declaration_identity: BridgeAsyncSourceDeclarationIdentity,
    lowering_identity: BridgeAsyncSourceLoweringIdentity,
    digest: Arc<str>,
    body: Arc<LoweringBodyStorage>,
    live_node: ResourceNodeId,
}

impl LoweredBridgeAsyncSourceDeclaration {
    pub(crate) fn from_installed(
        identity: impl Into<Arc<str>>,
        descriptor: LoweredResourceDescriptor,
        storage: Option<OriginalLoweringStorage>,
    ) -> Self {
        let node = descriptor.node();
        Self::new(
            identity,
            node,
            LoweringBodyStorage::retain(descriptor, storage),
        )
    }

    pub(crate) fn reissued(&self, identity: Arc<str>, node: ResourceNodeId) -> Self {
        Self::new(identity, node, self.body.clone())
    }

    fn new(
        identity: impl Into<Arc<str>>,
        live_node: ResourceNodeId,
        body: Arc<LoweringBodyStorage>,
    ) -> Self {
        let descriptor = &body.descriptor;
        let declaration_identity =
            BridgeAsyncSourceDeclarationIdentity::admit_bridge_owned(identity);
        let policy = descriptor.lowered_policy_bundle();
        let basis = format!(
            "bridge-async-lowering|declaration={}|payload-contract={}|registry={}|bundle={}|retry={}|timeout={}|cancellation={}",
            declaration_identity.as_str(),
            descriptor.payload_contract_digest().as_str(),
            policy.registry_digest().as_str(),
            policy.bundle_digest().as_str(),
            descriptor.retry_decision_plan().decision_digest().as_str(),
            descriptor.timeout_decision_plan().decision_digest().as_str(),
            descriptor.cancellation_decision_plan().decision_digest().as_str(),
        );
        let digest: Arc<str> = canonical_digest(&basis)
            .for_domain("bridge-async-lowering")
            .into();
        Self {
            declaration_identity,
            lowering_identity: BridgeAsyncSourceLoweringIdentity::admit_bridge_owned(
                digest.clone(),
            ),
            digest,
            body,
            live_node,
        }
    }

    pub fn declaration_identity(&self) -> &BridgeAsyncSourceDeclarationIdentity {
        &self.declaration_identity
    }

    pub fn declaration_identity_for_reporting(&self) -> &str {
        self.declaration_identity.as_str()
    }

    pub fn lowering_identity(&self) -> &BridgeAsyncSourceLoweringIdentity {
        &self.lowering_identity
    }

    pub fn digest(&self) -> &str {
        &self.digest
    }

    pub(crate) fn live_node(&self) -> ResourceNodeId {
        self.live_node
    }

    /// The immutable descriptor that established this source's policy.
    pub fn resource_descriptor(&self) -> Option<&LoweredResourceDescriptor> {
        Some(self.descriptor())
    }

    pub(crate) fn descriptor(&self) -> &LoweredResourceDescriptor {
        &self.body.descriptor
    }
}
