mod command;
pub(in crate::physical_runtime) use command::PhysicalInspectionExecutorCommand;
mod joined_outcome;
mod outcome;
pub(super) mod settlement;

pub(in crate::physical_runtime) use command::{
    PhysicalCheckpointCommandPayload, PhysicalCheckpointExecutorCommand,
    PhysicalMetadataExecutorCommand, PhysicalPublicationExecutorCommand,
    PhysicalReadExecutorCommand, PhysicalResidencyWritebackExecutorCommand,
    PhysicalWalAppendExecutorCommand, PhysicalWalBarrierExecutorCommand,
    PhysicalWalFrameCompletionBinding, PhysicalWalReclamationExecutorCommand,
    PhysicalWalSegmentCreateExecutorCommand, PhysicalWriteExecutorCommand,
};
pub use command::{
    PhysicalExecutorCommand, PhysicalExecutorCommandDenial, PhysicalPublicationEffect,
};
pub use joined_outcome::{
    PhysicalWorkBatchDenial, PhysicalWorkExecutionBatchOutcome, PhysicalWorkExecutionOutcome,
};
pub use outcome::PhysicalEffectRecoveryObligation;
pub use outcome::{
    CompletedPhysicalCheckpointAction, CompletedPhysicalPublicationEffect,
    CompletedPhysicalWalBarrier, CompletedPhysicalWalReclamationAction,
};
pub(in crate::physical_runtime) use outcome::{
    IndeterminatePhysicalCheckpointAction, IndeterminatePhysicalPublicationEffect,
    IndeterminatePhysicalWalBarrier, IndeterminatePhysicalWalReclamationAction,
    PhysicalExecutorDispatch, PhysicalExecutorOutcome, PhysicalResidencyWritebackCompletion,
};
pub(in crate::physical_runtime) use settlement::PhysicalWorkSettlement;
pub use settlement::{
    PhysicalWorkCompletionPosture, PhysicalWorkEffectFate, PhysicalWorkHealthRevocation,
    PhysicalWorkNoEffectEvidence, PhysicalWorkPublicationResiduePosture,
    PhysicalWorkSettlementEvidence, PhysicalWorkTerminalCause, PhysicalWorkTerminalFailure,
};
