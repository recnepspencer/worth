use crate::identity::{
    AdmittedSubscriptionIdentityTag, BridgeIdentity, SubscriptionBasisIdentityTag,
    SubscriptionDeclarationFamilyIdentityTag, SubscriptionDeclarationIdentityTag,
    SubscriptionFamilyRegistryIdentityTag, SubscriptionLifecycleIdentityTag,
    SubscriptionMixedCauseDeniedCauseIdentityTag, SubscriptionMixedCauseOrderedCauseIdentityTag,
    SubscriptionMixedCauseOrderingIdentityTag, SubscriptionMixedCauseOrderingRequestIdentityTag,
    SubscriptionMixedCauseSuppressedCauseIdentityTag, SubscriptionPreviewActiveIdentityTag,
    SubscriptionPreviewBasisIdentityTag, SubscriptionPreviewLifecycleIdentityTag,
    SubscriptionPreviewParentBasisIdentityTag, SubscriptionPreviewResidueScopeIdentityTag,
    SubscriptionPreviewScopeIdentityTag, SubscriptionSignalStrategyIdentityTag,
};

pub type BridgeSubscriptionDeclarationFamilyIdentity =
    BridgeIdentity<SubscriptionDeclarationFamilyIdentityTag>;
pub type BridgeSubscriptionDeclarationIdentity = BridgeIdentity<SubscriptionDeclarationIdentityTag>;
pub type BridgeSubscriptionFamilyRegistryIdentity =
    BridgeIdentity<SubscriptionFamilyRegistryIdentityTag>;
pub type BridgeSubscriptionBasisIdentity = BridgeIdentity<SubscriptionBasisIdentityTag>;
pub type BridgeSignalStrategyIdentity = BridgeIdentity<SubscriptionSignalStrategyIdentityTag>;
pub type BridgeAdmittedSubscriptionIdentity = BridgeIdentity<AdmittedSubscriptionIdentityTag>;
pub type BridgeSubscriptionLifecycleIdentity = BridgeIdentity<SubscriptionLifecycleIdentityTag>;
pub type BridgeSubscriptionMixedCauseOrderingRequestIdentity =
    BridgeIdentity<SubscriptionMixedCauseOrderingRequestIdentityTag>;
pub type BridgeSubscriptionMixedCauseOrderedCauseIdentity =
    BridgeIdentity<SubscriptionMixedCauseOrderedCauseIdentityTag>;
pub type BridgeSubscriptionMixedCauseSuppressedCauseIdentity =
    BridgeIdentity<SubscriptionMixedCauseSuppressedCauseIdentityTag>;
pub type BridgeSubscriptionMixedCauseDeniedCauseIdentity =
    BridgeIdentity<SubscriptionMixedCauseDeniedCauseIdentityTag>;
pub type BridgeSubscriptionMixedCauseOrderingIdentity =
    BridgeIdentity<SubscriptionMixedCauseOrderingIdentityTag>;
pub type BridgeSubscriptionPreviewBasisIdentity =
    BridgeIdentity<SubscriptionPreviewBasisIdentityTag>;
pub type BridgePreviewActiveSubscriptionIdentity =
    BridgeIdentity<SubscriptionPreviewActiveIdentityTag>;
pub type BridgeSubscriptionPreviewScopeIdentity =
    BridgeIdentity<SubscriptionPreviewScopeIdentityTag>;
pub type BridgeSubscriptionPreviewParentBasisIdentity =
    BridgeIdentity<SubscriptionPreviewParentBasisIdentityTag>;
pub type BridgeSubscriptionPreviewLifecycleIdentity =
    BridgeIdentity<SubscriptionPreviewLifecycleIdentityTag>;
pub type BridgeSubscriptionPreviewResidueScopeIdentity =
    BridgeIdentity<SubscriptionPreviewResidueScopeIdentityTag>;
