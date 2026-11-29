use super::super::super::{readmission, readmission_cleanup};
use crate::domain_computation::managed_run::execution_lane::Direct;

pub type WorthQueryReadmittedDirectConvergenceIteration =
    readmission::ReadmittedConvergenceIteration<Direct>;
pub type WorthQueryDirectConvergenceReadmissionDenied =
    readmission::ConvergenceReadmissionDenied<Direct>;
pub type WorthQueryDirectConvergenceReadmissionOutcome =
    readmission::ConvergenceReadmissionOutcome<Direct>;
pub type WorthQueryDirectConvergenceReadmissionRecoveryRequired =
    readmission::ConvergenceReadmissionRecoveryRequired<Direct>;
pub type WorthQueryDirectConvergenceReadmissionTerminalRecovery =
    readmission::ConvergenceReadmissionTerminalRecovery<Direct>;
pub type WorthQueryDirectConvergenceReadmissionYieldReassemblyRecovery =
    readmission::ConvergenceReadmissionYieldReassemblyRecovery<Direct>;
pub type WorthQueryDirectConvergenceYieldReassembled =
    readmission::ConvergenceYieldReassembled<Direct>;
pub type WorthQueryDirectConvergenceYieldReassemblyOutcome =
    readmission::ConvergenceYieldReassemblyOutcome<Direct>;
pub type WorthQueryDirectConvergenceReadmissionCleanupOutcome =
    readmission_cleanup::ConvergenceReadmissionCleanupOutcome<Direct>;
pub type WorthQueryDirectConvergenceReadmissionCleanupPending =
    readmission_cleanup::ConvergenceReadmissionCleanupPending<Direct>;
pub type WorthQueryDirectConvergenceReadmissionCleanupReceipt =
    readmission_cleanup::ConvergenceReadmissionCleanupReceipt<Direct>;
pub type WorthQueryDirectConvergenceReadmissionCleanupRequired =
    readmission_cleanup::ConvergenceReadmissionCleanupRequired<Direct>;
