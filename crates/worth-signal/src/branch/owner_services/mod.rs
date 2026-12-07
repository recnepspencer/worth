//! Permanent assembly for independently borrowable Signal owner services.
//!
//! This module exposes the frozen public vocabulary and assembles the private
//! synchronization and capacity kernel consumed by later service phases.

mod initial_empty_stop;
mod owner_stop_denial;
pub use initial_empty_stop::{
    PreparedInitialEmptySignalStop, SignalInitialEmptyStopRefused,
    StoppedInitialEmptySignalAllocation,
};
pub use owner_stop_denial::SignalOwnerStopDenial;

mod admission_table;
mod basis_port;
mod branch_cell_state;
mod branch_execution_cell;
mod branch_registry;
mod cancellation;
mod cell_incarnation;
mod compatibility;
pub(crate) mod conditional_execution;
mod counters;
mod definition_publication_port;
mod durable_branch_handle;
mod durable_source_port;
mod lifecycle_observation;
mod lifecycle_port;
pub(crate) mod lifecycle_state;
mod mutation_port;
pub use durable_branch_handle::SignalDurableBranchHandle;
pub(crate) mod durable_publication;
pub use durable_publication::{
    SignalDurableAdvanceCompletion, SignalDurableAdvanceDenial, SignalDurableAdvanceDriveRefusal,
    SignalDurableAdvanceOutput, SignalDurableAdvanceProgress, SignalDurableAdvanceTask,
    SignalDurableBranchMutationPort, SignalDurableForkResult, SignalDurableOwnerEffect,
    SignalDurableRetirementDenial, SignalDurableTransactionResult,
};
pub use durable_source_port::{SignalDurableBranchSourcePort, SignalDurableSourceDenial};
mod operation_control;
pub(super) mod owner;
mod owner_backing;
mod owner_metadata;
mod service_ports;
mod unavailable;
mod workspace_port;
pub use workspace_port::{SignalWorkspacePort, SignalWorkspaceSelectionDenial};

pub(crate) use cancellation::SignalOwnerMovementPermit;
pub(in crate::branch) use cell_incarnation::SignalBranchCellIncarnation;

pub use basis_port::SignalBranchBasisPort;
pub(crate) use branch_cell_state::SignalBranchCellState;
pub use branch_cell_state::{
    InstalledSignalObservedChannel, SignalObservedIngestRefusal, SignalObservedPublication,
    SignalObservedSample, SignalObservedValue,
};
pub(crate) use branch_execution_cell::SignalBranchExecutionCell;
#[cfg(test)]
pub(crate) use branch_execution_cell::{
    SignalBranchCellAdmissionDenial, SignalBranchCellPoisonRecovery, SignalBranchCellWork,
};
#[cfg(test)]
pub(crate) use branch_registry::SignalBranchRegistryPoisonRecovery;
pub(crate) use branch_registry::{
    SignalBranchRegistry, SignalBranchRegistryDenial, SignalBranchRetirement,
};
pub use conditional_execution::{
    SignalCommittedPatchDeliveryCompletion, SignalCommittedPatchDeliveryDenial,
    SignalCommittedPatchDeliveryRequest, SignalCommittedPatchTarget,
    SignalConditionalDefinitionAdvanceBinding, SignalConditionalDefinitionPublicationOperation,
    SignalConditionalEvaluationAdmission, SignalConditionalEvaluationBindingEvidence,
    SignalConditionalEvaluationReadmission, SignalConditionalEvaluationReadmissionCounters,
    SignalConditionalEvaluationReadmissionDenial, SignalConditionalEvaluationReadmissionRequest,
    SignalConditionalEvaluationSourceEvidence, SignalConditionalExecutionPort,
    SignalConditionalInstallationChangeDenial, SignalConditionalInstallationCustody,
    SignalConditionalInstallationExtensionCompletion, SignalConditionalInstallationExtensionDenial,
    SignalConditionalInstallationExtensionRequest, SignalConditionalReconstitutionReport,
    SignalConditionalRetentionObservation, SignalConditionalRetirementCompletion,
    SignalConditionalServiceCompletion, SignalConditionalServiceExecutionDenial,
    SignalConditionalServiceExecutionRequest, SignalConditionalServiceIssuanceDenial,
    SignalConditionalSuccessorTransition, SignalConditionalTemporalPartition,
    SignalConditionalTemporalPartitionDenial, SignalConditionalTemporalPreviousValueDenial,
    SignalConditionalTemporalPromotion, SignalConditionalTemporalPromotionView,
    SignalOwnedAsyncCompletionAdmission, SignalOwnedAsyncCompletionCommit,
    SignalOwnedAsyncManagedAdmission, SignalOwnedAsyncManagedProgress,
    SignalOwnedAsyncManagedQueueBinding, SignalOwnedAsyncManagedReport,
    SignalOwnedAsyncQueueDenial, SignalOwnedAsyncReleasedResource, SignalOwnedAsyncReleasedRetry,
    SignalOwnedAsyncRequestAdmission, SignalOwnedAsyncResourceReleaseRefusal,
    SignalOwnedAsyncRetentionStorageForTest, SignalOwnedAsyncRetryAdmission,
    SignalOwnedAsyncRetrySchedule, SignalOwnedAsyncRevalidationAdmission,
    SignalOwnedAsyncSourceBinding, SignalOwnedAsyncTimeoutAdmission,
    SignalPreparedConditionalInstallationExtension,
};
pub(crate) use counters::SignalOwnerServiceCounters;
pub use lifecycle_port::SignalBranchLifecyclePort;
#[cfg(test)]
pub(in crate::branch) use lifecycle_state::SignalOwnerLifecyclePoisonRecovery;
pub(in crate::branch) use lifecycle_state::{
    SignalOwnerAdmissionDenial, SignalOwnerLifecycleIdentity, SignalOwnerLifecycleState,
    SignalOwnerOperationAdmission,
};
pub use mutation_port::{SignalBranchForkReservation, SignalBranchMutationPort};
pub(crate) use owner::{
    SignalOwner, SignalOwnerRoot, SignalSealedOwnerRoot, DEFAULT_MAXIMUM_LIVE_SIGNAL_BRANCHES,
};

pub use cancellation::{SignalOwnerCancellationSource, SignalOwnerCancellationToken};
pub use counters::SignalOwnerServiceCostSnapshot;
pub use definition_publication_port::{
    AdmittedSignalConditionalDefinitionPublication, SignalConditionalDefinitionPublicationPort,
};
pub use lifecycle_observation::SignalOwnerLifecycleObservation;
pub use operation_control::{
    SignalOwnerOperationBoundaryForTest, SignalOwnerOperationControlForTest,
    SignalOwnerOperationPauseForTest,
};
pub use owner::SignalOwnerServiceIssuanceDenial;
pub use service_ports::SignalOwnerServicePorts;
pub use unavailable::SignalOwnerUnavailable;

#[cfg(test)]
#[path = "mod_inline_type_budget.rs"]
pub(crate) mod inline_type_budget;
#[cfg(test)]
mod tests;
