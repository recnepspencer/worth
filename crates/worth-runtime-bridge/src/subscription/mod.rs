mod admission;
mod basis;
mod counters;
mod declaration;
mod declaration_family;
mod declaration_identity;
mod family_registry;
mod lifecycle;
mod mixed_cause;
mod preview;
mod rejection;
mod signal_strategy;

pub use admission::{
    AdmittedBridgeSubscription, BridgeSubscriptionAdmissionRejection,
    BridgeSubscriptionAdmissionRejectionKind,
};
pub use basis::{
    BridgeSubscriptionBasisKind, BridgeSubscriptionBasisRequest,
    BridgeSubscriptionBasisResolutionFailure, BridgeSubscriptionBasisResolutionFailureKind,
    ValidatedSubscriptionBasisBinding,
};
pub use counters::BridgeSubscriptionCounters;
pub(crate) use declaration::{
    subscription_slice_target_identity, BridgeSubscriptionSliceTargetIdentity,
};
pub use declaration::{
    BridgeSubscriptionDeclaration, BridgeSubscriptionDeliveryIntentClass,
    NormalizedSubscriptionSliceIntent, NormalizedSubscriptionSliceIntentError,
    NormalizedSubscriptionSliceIntentErrorKind,
};
pub use declaration_family::{
    BridgeSubscriptionDeclarationFamily, BridgeSubscriptionDeclarationFamilyKind,
};
pub use declaration_identity::{
    BridgeAdmittedSubscriptionIdentity, BridgePreviewActiveSubscriptionIdentity,
    BridgeSignalStrategyIdentity, BridgeSubscriptionBasisIdentity,
    BridgeSubscriptionDeclarationFamilyIdentity, BridgeSubscriptionDeclarationIdentity,
    BridgeSubscriptionFamilyRegistryIdentity, BridgeSubscriptionLifecycleIdentity,
    BridgeSubscriptionMixedCauseDeniedCauseIdentity,
    BridgeSubscriptionMixedCauseOrderedCauseIdentity, BridgeSubscriptionMixedCauseOrderingIdentity,
    BridgeSubscriptionMixedCauseOrderingRequestIdentity,
    BridgeSubscriptionMixedCauseSuppressedCauseIdentity, BridgeSubscriptionPreviewBasisIdentity,
    BridgeSubscriptionPreviewLifecycleIdentity, BridgeSubscriptionPreviewParentBasisIdentity,
    BridgeSubscriptionPreviewResidueScopeIdentity, BridgeSubscriptionPreviewScopeIdentity,
};
#[cfg(test)]
pub(crate) use family_registry::phase_one_subscription_families;
pub(crate) use family_registry::{
    freeze_subscription_family_registry, FrozenSubscriptionFamilyRegistration,
    FrozenSubscriptionFamilyRegistry,
};
pub use lifecycle::{
    BridgeSubscriptionActivationReady, BridgeSubscriptionLifecycleRecord,
    BridgeSubscriptionLifecycleStateKind,
};
pub use mixed_cause::{
    BridgeDeniedMixedCause, BridgeMixedCauseAsyncResultCause,
    BridgeMixedCauseAsyncResultDisposition, BridgeMixedCauseAsyncResultTransition,
    BridgeMixedCauseComparisonEvidence, BridgeMixedCauseComparisonReasonKind,
    BridgeMixedCauseDeniedKind, BridgeMixedCauseOrderFamilyKind, BridgeMixedCauseOrdering,
    BridgeMixedCauseOrderingInput, BridgeMixedCauseOrderingLaneKind,
    BridgeMixedCauseOrderingRequest, BridgeMixedCauseSuppressedKind, BridgeMixedCauseTemporalInput,
    BridgeOrderedMixedCause, BridgeSuppressedMixedCause,
};
pub use preview::{BridgePreviewActiveSubscription, BridgeSubscriptionPreviewBasisBinding};
pub use rejection::{
    BridgeSubscriptionDeclarationRejection, BridgeSubscriptionDeclarationRejectionKind,
};
pub use signal_strategy::{BridgeSignalStrategyDescriptor, BridgeSignalStrategyKind};

pub mod live;
