mod home_program_binding;
pub use home_program_binding::{PreparedWorldHomeProgramBinding, WorldHomeProgramBindingDenial};
mod clock;
mod close;
pub(crate) use close::{checkpoint_close_step, RecoveredCloseReceipt};
pub mod owner;
pub(crate) use owner::WorldDurableCreationCustody;
mod owner_backing;
mod owner_inputs;
mod ports;

pub use clock::{RuntimeWorldClock, RuntimeWorldInstant};
pub use close::{
    RuntimeWorldCloseDenial, RuntimeWorldCloseReport, RuntimeWorldRecoveredCustodyReport,
    RuntimeWorldResultSnapshotCleanup, RuntimeWorldResultSnapshotCleanupDenial,
    RuntimeWorldResultSnapshotCleanupProgress, RuntimeWorldRetainedRecordReport,
};
pub use owner::{
    RuntimeWorldOwnedAsyncManagedRevalidationDenial, RuntimeWorldOwnedAsyncRequestAdmissionDenial,
    RuntimeWorldOwnerRoot,
};
pub use owner_inputs::RuntimeWorldOwnerInputs;
#[cfg(test)]
pub(crate) use ports::{
    RuntimeWorldBranchCreationRequest, RuntimeWorldBranchService, RuntimeWorldObservationService,
    RuntimeWorldRecoveryService,
};
pub(crate) use ports::{RuntimeWorldOwnerExecutionService, RuntimeWorldPreparationService};
pub use ports::{RuntimeWorldOwnerLifecycleObservation, RuntimeWorldOwnerUnavailable};

pub(crate) mod availability;
mod builder;
mod execution;
pub use execution::{RuntimeWorldBuildDenial, RuntimeWorldExecutionPlacement};
mod public_owner;
mod service_ports;
pub use builder::{
    MissingRuntimeWorldInput, RuntimeWorldOwnerBuilder, RuntimeWorldUnboundHomeBuilder,
};
pub use public_owner::RuntimeWorldOwner;
pub use service_ports::*;

pub use ports::{
    RuntimeWorldBranchCreationCompletion, RuntimeWorldBranchCreationNoEffect,
    RuntimeWorldBranchCreationOutcome, RuntimeWorldBranchCreationRelease,
    RuntimeWorldHomeBranchCreationRequest,
};

mod service_denial;
pub use service_denial::RuntimeWorldServiceDenial;

#[path = "operation_control.rs"]
pub(crate) mod operation_control_for_test;
pub use operation_control_for_test::{
    RuntimeWorldOperationControlForTest, RuntimeWorldProductCurrentnessPauseForTest,
};

#[cfg(test)]
pub(crate) use ports::RuntimeWorldProductPublicationService;

mod read_observation;
pub use read_observation::{
    world_branch_reads_on_this_thread_for_test, RuntimeWorldReadObservation,
};

pub use close::{
    RetiredRuntimeWorldHome, RuntimeWorldHomeRetirement, RuntimeWorldHomeRetirementDenial,
    RuntimeWorldHomeRetirementProgress,
};

mod authored_signal;
pub(crate) use authored_signal::PreparedWorldSignalFork;
pub use authored_signal::{
    RuntimeWorldAuthoredSignalAttachment, RuntimeWorldAuthoredSignalAttachmentDenial,
};
pub use authored_signal::{
    WorldSignalForkPreparationDenial, WorldSignalLegDenial, WorldSignalRetirementDenial,
};

mod signal_services;

pub use builder::RuntimeWorldAuthoredHomeBuilder;

pub use service_ports::{ProductBranchNavigationDenial, ProductRootAdoptionDenial};

pub(crate) mod workspace_metadata;
pub use workspace_metadata::{ProductNavigationPrincipal, RecoveredNavigationAudit};
