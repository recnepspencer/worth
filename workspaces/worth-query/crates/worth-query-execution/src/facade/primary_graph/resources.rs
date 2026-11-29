//! Primary Graph external resource contracts.
pub use crate::domain_computation::primary_graph::application_resource::{
    WorthQueryApplicationResource, WorthQueryApplicationResourceProvider,
    WorthQueryApplicationResourceReceipt, WorthQueryApplicationResourcesRequest,
    WorthQueryClosedResource, WorthQueryResourceActionDenial, WorthQueryResourceCancellation,
    WorthQueryResourceCleanupDetail, WorthQueryResourceCleanupPosture,
    WorthQueryResourceColdRelease, WorthQueryResourceEffectRefusal, WorthQueryResourceFrameKind,
    WorthQueryResourceIngressDenial, WorthQueryResourceIngressWriter,
    WorthQueryResourceOwnedEffectStartStop, WorthQueryResourceProviderAttempt,
    WorthQueryResourceProviderFailure, WorthQueryResourceRecoveryCloseStop,
    WorthQueryResourceRevalidation, WorthQueryResourceStartStop, WorthQueryResourceState,
    WorthQueryResourceStopKind, WorthQueryResourceTerminal, WorthQueryResourceVerificationFailure,
    WorthQueryResourceVerifiedFrame, WorthQueryResourceWritebackDenial,
    WorthQueryRetainedResourceState,
};

pub use worth_foundational::facade::OwnedAsyncObligationIdentity;

pub use worth_runtime_bridge::facade::{
    BridgeAsyncCompletionAdmissionReport, BridgeAsyncCompletionRejection,
    BridgeAsyncRevalidationLineage, BridgeOwnedAsyncManagedDenial,
};
