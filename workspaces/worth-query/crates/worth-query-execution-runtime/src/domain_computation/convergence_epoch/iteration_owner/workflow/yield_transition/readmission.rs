use super::super::super::{readmission, readmission_cleanup};
use crate::domain_computation::managed_run::execution_lane::Workflow;

pub type WorthQueryReadmittedWorkflowConvergenceIteration =
    readmission::ReadmittedConvergenceIteration<Workflow>;
pub type WorthQueryWorkflowConvergenceReadmissionDenied =
    readmission::ConvergenceReadmissionDenied<Workflow>;
pub type WorthQueryWorkflowConvergenceReadmissionOutcome =
    readmission::ConvergenceReadmissionOutcome<Workflow>;
pub type WorthQueryWorkflowConvergenceReadmissionRecoveryRequired =
    readmission::ConvergenceReadmissionRecoveryRequired<Workflow>;
pub type WorthQueryWorkflowConvergenceReadmissionTerminalRecovery =
    readmission::ConvergenceReadmissionTerminalRecovery<Workflow>;
pub type WorthQueryWorkflowConvergenceReadmissionYieldReassemblyRecovery =
    readmission::ConvergenceReadmissionYieldReassemblyRecovery<Workflow>;
pub type WorthQueryWorkflowConvergenceYieldReassembled =
    readmission::ConvergenceYieldReassembled<Workflow>;
pub type WorthQueryWorkflowConvergenceYieldReassemblyOutcome =
    readmission::ConvergenceYieldReassemblyOutcome<Workflow>;
pub type WorthQueryWorkflowConvergenceReadmissionCleanupOutcome =
    readmission_cleanup::ConvergenceReadmissionCleanupOutcome<Workflow>;
pub type WorthQueryWorkflowConvergenceReadmissionCleanupPending =
    readmission_cleanup::ConvergenceReadmissionCleanupPending<Workflow>;
pub type WorthQueryWorkflowConvergenceReadmissionCleanupReceipt =
    readmission_cleanup::ConvergenceReadmissionCleanupReceipt<Workflow>;
pub type WorthQueryWorkflowConvergenceReadmissionCleanupRequired =
    readmission_cleanup::ConvergenceReadmissionCleanupRequired<Workflow>;
