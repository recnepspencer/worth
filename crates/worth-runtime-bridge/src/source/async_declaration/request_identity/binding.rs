use crate::canonical_digest::canonical_digest;

use std::sync::Arc;

use crate::identity::{AsyncRequestBasisBindingIdentityTag, BridgeIdentity};

use super::super::{
    BridgeAsyncSourceDeclarationIdentity, BridgeAsyncSourceLoweringIdentity,
    LoweredBridgeAsyncSourceDeclaration,
};
use super::truth_basis::{BridgeAsyncRequestTruthViewBasis, BridgeAsyncRequestTruthViewBasisKind};

pub type BridgeAsyncRequestBasisBindingIdentity =
    BridgeIdentity<AsyncRequestBasisBindingIdentityTag>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedBridgeAsyncRequestBasisBinding {
    binding_identity: BridgeAsyncRequestBasisBindingIdentity,
    declaration_identity: BridgeAsyncSourceDeclarationIdentity,
    lowering_identity: BridgeAsyncSourceLoweringIdentity,
    truth_view_basis: BridgeAsyncRequestTruthViewBasis,
    canonical_basis: Arc<str>,
    digest: Arc<str>,
}

impl ValidatedBridgeAsyncRequestBasisBinding {
    pub fn bind(
        lowered: &LoweredBridgeAsyncSourceDeclaration,
        truth_view_basis: BridgeAsyncRequestTruthViewBasis,
    ) -> Self {
        let canonical_basis = Arc::<str>::from(format!(
            "bridge-async-request-basis-binding|declaration={}|lowering={}|truth-view-basis={}|truth-view-kind={:?}",
            lowered.declaration_identity().as_str(),
            lowered.lowering_identity().as_str(),
            truth_view_basis.digest(),
            truth_view_basis.kind(),
        ));
        let digest = canonical_digest(&canonical_basis);
        Self {
            binding_identity: BridgeAsyncRequestBasisBindingIdentity::admit_bridge_owned(
                digest.for_domain("bridge-async-request-basis-binding-id"),
            ),
            declaration_identity: lowered.declaration_identity().clone(),
            lowering_identity: lowered.lowering_identity().clone(),
            truth_view_basis,
            canonical_basis,
            digest: Arc::from(digest.for_domain("bridge-async-request-basis-binding")),
        }
    }

    pub fn binding_identity(&self) -> &BridgeAsyncRequestBasisBindingIdentity {
        &self.binding_identity
    }

    pub fn declaration_identity(&self) -> &BridgeAsyncSourceDeclarationIdentity {
        &self.declaration_identity
    }

    pub fn lowering_identity(&self) -> &BridgeAsyncSourceLoweringIdentity {
        &self.lowering_identity
    }

    pub fn truth_view_basis(&self) -> &BridgeAsyncRequestTruthViewBasis {
        &self.truth_view_basis
    }

    pub fn truth_view_basis_kind(&self) -> BridgeAsyncRequestTruthViewBasisKind {
        self.truth_view_basis.kind()
    }

    pub fn canonical_basis(&self) -> &str {
        self.canonical_basis.as_ref()
    }

    pub fn digest(&self) -> &str {
        self.digest.as_ref()
    }
}
