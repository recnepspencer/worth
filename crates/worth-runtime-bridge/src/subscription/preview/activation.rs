use crate::canonical_digest::canonical_digest;

use std::sync::Arc;

use crate::preview::{BridgePreviewSessionIdentity, BridgePreviewSessionLivenessObserver};

use super::super::{
    BridgeAdmittedSubscriptionIdentity, BridgePreviewActiveSubscriptionIdentity,
    BridgeSubscriptionActivationReady, BridgeSubscriptionCounters,
    BridgeSubscriptionLifecycleIdentity, BridgeSubscriptionPreviewBasisIdentity,
    BridgeSubscriptionPreviewLifecycleIdentity, BridgeSubscriptionPreviewParentBasisIdentity,
    BridgeSubscriptionPreviewResidueScopeIdentity, BridgeSubscriptionPreviewScopeIdentity,
};
use super::basis::BridgeSubscriptionPreviewBasisBinding;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgePreviewActiveSubscription {
    preview_active_subscription_identity: BridgePreviewActiveSubscriptionIdentity,
    preview_basis_identity: BridgeSubscriptionPreviewBasisIdentity,
    preview_scope_identity: BridgeSubscriptionPreviewScopeIdentity,
    preview_parent_basis_identity: BridgeSubscriptionPreviewParentBasisIdentity,
    preview_lifecycle_identity: BridgeSubscriptionPreviewLifecycleIdentity,
    preview_residue_scope_identity: BridgeSubscriptionPreviewResidueScopeIdentity,
    pub(crate) session: BridgePreviewSessionLivenessObserver,
    preview_basis_digest: Arc<str>,
    parent_truth_view_basis_digest: Arc<str>,
    admitted_subscription_identity: BridgeAdmittedSubscriptionIdentity,
    activation_lifecycle_identity: BridgeSubscriptionLifecycleIdentity,
    counters: BridgeSubscriptionCounters,
    canonical_basis: Arc<str>,
    digest: Arc<str>,
}

impl BridgePreviewActiveSubscription {
    pub fn bind(
        activation_ready: BridgeSubscriptionActivationReady,
        preview_basis: BridgeSubscriptionPreviewBasisBinding,
    ) -> Self {
        let canonical_basis = Arc::<str>::from(format!(
            "bridge-preview-active-subscription|ready={}|preview-basis={}|preview-scope={}|preview-parent-basis={}|preview-lifecycle={}|preview-residue-scope={}|preview-session={}|preview-basis-digest={}|parent-truth-view={}|admitted={}|lifecycle={}",
            activation_ready.digest(),
            preview_basis.preview_basis_identity().as_str(),
            preview_basis.preview_scope_identity().as_str(),
            preview_basis.preview_parent_basis_identity().as_str(),
            preview_basis.preview_lifecycle_identity().as_str(),
            preview_basis.preview_residue_scope_identity().as_str(),
            preview_basis.preview_session_identity().as_str(),
            preview_basis.digest(),
            preview_basis.parent_truth_view_basis_digest(),
            activation_ready.admitted().admitted_subscription_identity().as_str(),
            activation_ready.lifecycle_record().lifecycle_identity().as_str(),
        ));
        let digest = canonical_digest(&canonical_basis);
        Self {
            preview_active_subscription_identity:
                BridgePreviewActiveSubscriptionIdentity::admit_bridge_owned(
                    digest.for_domain("bridge-preview-active-subscription-id"),
                ),
            preview_basis_identity: preview_basis.preview_basis_identity,
            preview_scope_identity: preview_basis.preview_scope_identity,
            preview_parent_basis_identity: preview_basis.preview_parent_basis_identity,
            preview_lifecycle_identity: preview_basis.preview_lifecycle_identity,
            preview_residue_scope_identity: preview_basis.preview_residue_scope_identity,
            session: preview_basis.session,
            preview_basis_digest: preview_basis.digest,
            parent_truth_view_basis_digest: preview_basis.parent_truth_view_basis_digest,
            admitted_subscription_identity: activation_ready
                .admitted()
                .admitted_subscription_identity()
                .clone(),
            activation_lifecycle_identity: activation_ready
                .lifecycle_record()
                .lifecycle_identity()
                .clone(),
            counters: BridgeSubscriptionCounters::from_subscription_preview_activation(),
            canonical_basis,
            digest: Arc::from(digest.for_domain("bridge-preview-active-subscription")),
        }
    }

    pub fn preview_active_subscription_identity(&self) -> &BridgePreviewActiveSubscriptionIdentity {
        &self.preview_active_subscription_identity
    }
    pub fn preview_basis_identity(&self) -> &BridgeSubscriptionPreviewBasisIdentity {
        &self.preview_basis_identity
    }
    pub fn preview_scope_identity(&self) -> &BridgeSubscriptionPreviewScopeIdentity {
        &self.preview_scope_identity
    }
    pub fn preview_parent_basis_identity(&self) -> &BridgeSubscriptionPreviewParentBasisIdentity {
        &self.preview_parent_basis_identity
    }
    pub fn preview_lifecycle_identity(&self) -> &BridgeSubscriptionPreviewLifecycleIdentity {
        &self.preview_lifecycle_identity
    }
    pub fn preview_residue_scope_identity(&self) -> &BridgeSubscriptionPreviewResidueScopeIdentity {
        &self.preview_residue_scope_identity
    }
    pub fn preview_session_identity(&self) -> &BridgePreviewSessionIdentity {
        self.session.session_identity()
    }
    pub fn preview_basis_digest(&self) -> &str {
        self.preview_basis_digest.as_ref()
    }
    pub fn parent_truth_view_basis_digest(&self) -> &str {
        self.parent_truth_view_basis_digest.as_ref()
    }
    pub fn admitted_subscription_identity(&self) -> &BridgeAdmittedSubscriptionIdentity {
        &self.admitted_subscription_identity
    }
    pub fn activation_lifecycle_identity(&self) -> &BridgeSubscriptionLifecycleIdentity {
        &self.activation_lifecycle_identity
    }
    pub fn counters(&self) -> &BridgeSubscriptionCounters {
        &self.counters
    }
    pub fn digest(&self) -> &str {
        self.digest.as_ref()
    }
}
