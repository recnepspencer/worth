use super::super::{
    readmission::YieldedConvergenceIteration, yield_cleanup, yield_iteration, yield_recovery,
};
use crate::domain_computation::managed_run::{
    execution_lane::Workflow, outcomes::WorthQueryYieldOutcome,
    paused_graph_execution::PausedGraphExecution,
};
use crate::domain_computation::{
    WorthQueryWorkflowYieldDenied, WorthQueryWorkflowYieldRecoveryRequired,
    WorthQueryYieldedWorkflowRun,
};
use yield_iteration::YieldLane;
use yield_recovery::YieldRecoveryLane;

mod readmission;
mod test_phase_custody;

pub use readmission::{
    WorthQueryReadmittedWorkflowConvergenceIteration,
    WorthQueryWorkflowConvergenceReadmissionCleanupOutcome,
    WorthQueryWorkflowConvergenceReadmissionCleanupPending,
    WorthQueryWorkflowConvergenceReadmissionCleanupReceipt,
    WorthQueryWorkflowConvergenceReadmissionCleanupRequired,
    WorthQueryWorkflowConvergenceReadmissionDenied,
    WorthQueryWorkflowConvergenceReadmissionOutcome,
    WorthQueryWorkflowConvergenceReadmissionRecoveryRequired,
    WorthQueryWorkflowConvergenceReadmissionTerminalRecovery,
    WorthQueryWorkflowConvergenceReadmissionYieldReassemblyRecovery,
    WorthQueryWorkflowConvergenceYieldReassembled,
    WorthQueryWorkflowConvergenceYieldReassemblyOutcome,
};

pub type WorthQueryYieldedWorkflowConvergenceIteration = YieldedConvergenceIteration<Workflow>;
pub type WorthQueryDeniedWorkflowConvergenceYield =
    yield_iteration::ConvergenceYieldDenied<Workflow>;
pub type WorthQueryWorkflowConvergenceYieldOutcome =
    yield_iteration::ConvergenceYieldOutcome<Workflow>;
pub type WorthQueryWorkflowConvergenceYieldCleanupOutcome =
    yield_cleanup::WorkflowConvergenceYieldCleanupOutcome;
pub type WorthQueryWorkflowConvergenceYieldCleanupReceipt =
    yield_cleanup::ConvergenceYieldReceipt<Workflow, yield_cleanup::NormalCleanup>;
pub type WorthQueryWorkflowConvergenceYieldRecoveryRequired =
    yield_recovery::ConvergenceYieldRecovery<Workflow>;
pub type WorthQueryWorkflowConvergenceYieldRunningRecovery =
    yield_recovery::YieldRunningRecovery<Workflow>;
pub type WorthQueryWorkflowConvergenceYieldTerminalCleanupRequired =
    yield_recovery::YieldTerminalCleanup<Workflow>;
pub type WorthQueryWorkflowConvergenceYieldRecoveryCleanupReceipt =
    yield_cleanup::ConvergenceYieldReceipt<Workflow, yield_cleanup::RecoveryCleanup>;

impl YieldLane for Workflow {
    type Denial = WorthQueryWorkflowYieldDenied;

    fn yield_managed(
        paused: PausedGraphExecution<Self>,
    ) -> WorthQueryYieldOutcome<WorthQueryYieldedWorkflowRun, Self::Denial, Self::Recovery> {
        paused.yield_run()
    }

    fn into_paused(denial: Self::Denial) -> PausedGraphExecution<Self> {
        denial.into_paused()
    }
}

impl YieldRecoveryLane for Workflow {
    type Recovery = WorthQueryWorkflowYieldRecoveryRequired;

    fn running_attempt_recoverable(recovery: &Self::Recovery) -> bool {
        recovery.running_attempt_recoverable()
    }

    fn resume(recovery: Self::Recovery) -> Result<PausedGraphExecution<Self>, Self::Recovery> {
        recovery.into_paused()
    }
}

impl WorthQueryWorkflowConvergenceYieldTerminalCleanupRequired {
    pub fn finish(
        self,
    ) -> Result<
        WorthQueryWorkflowConvergenceYieldRecoveryCleanupOutcome,
        WorthQueryWorkflowConvergenceYieldRunningRecovery,
    > {
        self.finish_recovery(yield_recovery::finish_workflow_recovery)
    }
}

pub use yield_cleanup::WorkflowConvergenceYieldCleanupPending as WorthQueryWorkflowConvergenceYieldCleanupPending;
pub use yield_recovery::{
    WorkflowYieldRecoveryCleanupOutcome as WorthQueryWorkflowConvergenceYieldRecoveryCleanupOutcome,
    WorkflowYieldRecoveryCleanupPending as WorthQueryWorkflowConvergenceYieldRecoveryCleanupPending,
};
