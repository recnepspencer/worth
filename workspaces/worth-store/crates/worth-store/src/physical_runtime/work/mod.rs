mod admission;
mod authority;
mod command_storage;
mod concurrency_scope;
mod consumer_lifecycle;
mod declaration;
mod drain_observation;
mod effect_footprint;
mod execution;
pub(in crate::physical_runtime) use execution::PhysicalInspectionExecutorCommand;
mod identity;
mod observation;
mod profile;
mod progression;
mod recovery;
mod request;
mod scheduler_demand;
mod semantic_basis;
mod submission;
pub(in crate::physical_runtime) use submission::{
    PhysicalEffectActivity, PhysicalWorkSafeCancellation,
};

pub use authority::AdmittedPhysicalWorkAuthority;
pub(in crate::physical_runtime) use authority::PhysicalWorkAdmissionAuthority;
pub use concurrency_scope::{PhysicalWorkConcurrencyRelation, PhysicalWorkConcurrencyScope};
pub use consumer_lifecycle::{
    PhysicalEffectObligation, PhysicalWorkCancellationFailure, PhysicalWorkConsumerHandle,
};
pub(in crate::physical_runtime) use declaration::{
    PhysicalCheckpointWorkAction, PhysicalCheckpointWorkScope, PhysicalRootPublicationWorkAction,
    PhysicalRootPublicationWorkScope, PhysicalWalReclamationScope,
};
pub use declaration::{
    PhysicalWalAppendScope, PhysicalWalBarrierScope, PhysicalWalFrameWriteDisposition,
    PhysicalWorkDeclarationDenial, PhysicalWorkDurabilityRequirement, PhysicalWorkEffectClass,
    PhysicalWorkIntent, PhysicalWorkOperationFamily, PhysicalWorkRecoveryDisposition,
    PhysicalWorkScope,
};
pub use drain_observation::PhysicalWorkDrainObservation;
use drain_observation::{PhysicalWorkTerminalEvent, PhysicalWorkTerminalLedger};
pub(in crate::physical_runtime) use effect_footprint::{
    lower_artifact_locks, PhysicalEffectAdmission, PhysicalEffectAdmissionDenial,
    PhysicalEffectAdmissionLease,
};
pub use execution::{
    CompletedPhysicalCheckpointAction, CompletedPhysicalPublicationEffect,
    CompletedPhysicalWalBarrier, CompletedPhysicalWalReclamationAction, PhysicalExecutorCommand,
    PhysicalExecutorCommandDenial, PhysicalPublicationEffect, PhysicalWorkBatchDenial,
    PhysicalWorkEffectFate, PhysicalWorkExecutionBatchOutcome, PhysicalWorkExecutionOutcome,
    PhysicalWorkHealthRevocation, PhysicalWorkNoEffectEvidence,
    PhysicalWorkPublicationResiduePosture, PhysicalWorkSchedulerPosture,
    PhysicalWorkSettlementEvidence, PhysicalWorkTerminalCause, PhysicalWorkTerminalFailure,
};
pub use identity::{
    PhysicalEffectIdentity, PhysicalOperationIdentity, PhysicalWorkGeneration, PhysicalWorkIdentity,
};
pub use observation::{
    PhysicalWorkCausalObservation, PhysicalWorkCausalRecord, PhysicalWorkCounterSnapshot,
    PhysicalWorkCounterStage, PhysicalWorkObservation, PhysicalWorkPressureClass,
    PhysicalWorkShutdownObservation, PhysicalWorkTerminalDisposition,
    PhysicalWorkTerminalObservation, PhysicalWorkTerminalStage,
};
pub use profile::{
    PhysicalAspectPartition, PhysicalSignalAspectBinding, PhysicalSignalAspectBindingDigest,
    PhysicalSignalAspectBindingObservation, PhysicalSignalAspectDeclaration,
    PhysicalSignalAspectRole, PhysicalSignalProfileIdentity, PhysicalWorkCapacity,
    PhysicalWorkProfileDeclaration, PhysicalWorkProfileDenial, PhysicalWorkSignalFamily,
    PhysicalWorkSignalFamilySet,
};
pub(in crate::physical_runtime) use progression::PhysicalWorkReadinessEvidence;
pub use progression::{
    AdmittedPhysicalWork, DispatchedPhysicalWork, PhysicalWorkTicket, ReadyPhysicalWork,
    ResourceAdmittedPhysicalWork, SettledPhysicalWork,
};
#[cfg(feature = "recovery-runtime-owner")]
pub(in crate::physical_runtime) use recovery::admit_recovered_obligation;
pub use recovery::PhysicalCheckpointRecoveryAction;
pub use recovery::PhysicalRecoveryJournalCounters;
pub(in crate::physical_runtime) use recovery::{
    PhysicalEffectExposure, PhysicalEffectJournal, PhysicalEffectRecoveryInventory,
    PreparedPhysicalEffect,
};
pub use recovery::{
    PhysicalWorkRecoveryAdmissionCounters, PhysicalWorkRecoveryAdmissionObservation,
    PhysicalWorkRecoveryAdmissionOutcome, PhysicalWorkRecoveryIngressRejection,
    PhysicalWorkRecoveryObservationSubject,
};
pub use recovery::{PhysicalWorkRecoveryLocator, PhysicalWorkRecoveryTarget};
pub use request::{
    PhysicalMetadataReadWorkRequest, PhysicalMutationWorkRequest, PhysicalReadWorkRequest,
};
pub use scheduler_demand::{
    PhysicalSchedulerDemand, PhysicalSchedulerDenial, PhysicalWorkScheduler,
};
pub use semantic_basis::{
    PhysicalWorkSemanticBasis, PhysicalWorkSemanticBasisDenial, PhysicalWorkSemanticPosture,
};
pub use submission::{
    PhysicalMutationSubmission, PhysicalReadSubmission, PhysicalWorkCapacityDimension,
    PhysicalWorkSubmissionDeferred, PhysicalWorkSubmissionDenial, PhysicalWorkSubmissionFailure,
    PhysicalWorkSubmissionOutcome, PhysicalWorkSubmissionReceipt, PhysicalWorkSubmissionStale,
};

pub use admission::{PhysicalWorkAdmission, PhysicalWorkPreEffectDenial};
pub(in crate::physical_runtime) use declaration::PhysicalWorkIntentParts;
pub use execution::PhysicalEffectRecoveryObligation;
pub(in crate::physical_runtime) use execution::{
    IndeterminatePhysicalCheckpointAction, IndeterminatePhysicalPublicationEffect,
    IndeterminatePhysicalWalBarrier, IndeterminatePhysicalWalReclamationAction,
    PhysicalCheckpointCommandPayload, PhysicalCheckpointExecutorCommand, PhysicalExecutorDispatch,
    PhysicalExecutorOutcome, PhysicalMetadataExecutorCommand, PhysicalPublicationExecutorCommand,
    PhysicalReadExecutorCommand, PhysicalResidencyWritebackCompletion,
    PhysicalResidencyWritebackExecutorCommand, PhysicalWalAppendExecutorCommand,
    PhysicalWalBarrierExecutorCommand, PhysicalWalFrameCompletionBinding,
    PhysicalWalReclamationExecutorCommand, PhysicalWalSegmentCreateExecutorCommand,
    PhysicalWorkSettlement, PhysicalWriteExecutorCommand,
};
pub use profile::PhysicalSignalAspectBindingSet;
#[cfg(feature = "certification-test-authority")]
pub use submission::CertificationPhysicalSubmissionPauseGate;
pub(in crate::physical_runtime) use submission::{
    PhysicalMutationIdentityReservationError, PhysicalWorkStopKind,
    PhysicalWorkSubmissionFoundation, PhysicalWorkSubmissionOwner,
};
