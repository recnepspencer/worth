use super::super::{
    readmission::YieldedConvergenceIteration, yield_cleanup, yield_iteration, yield_recovery,
};
use crate::domain_computation::managed_run::{
    execution_lane::Direct, outcomes::WorthQueryYieldOutcome,
    paused_graph_execution::PausedGraphExecution,
};
use crate::domain_computation::{
    WorthQueryDirectYieldDenied, WorthQueryDirectYieldRecoveryRequired, WorthQueryYieldedDirectRun,
};
use yield_iteration::YieldLane;
use yield_recovery::YieldRecoveryLane;

mod readmission;
mod test_phase_custody;

pub use readmission::{
    WorthQueryDirectConvergenceReadmissionCleanupOutcome,
    WorthQueryDirectConvergenceReadmissionCleanupPending,
    WorthQueryDirectConvergenceReadmissionCleanupReceipt,
    WorthQueryDirectConvergenceReadmissionCleanupRequired,
    WorthQueryDirectConvergenceReadmissionDenied, WorthQueryDirectConvergenceReadmissionOutcome,
    WorthQueryDirectConvergenceReadmissionRecoveryRequired,
    WorthQueryDirectConvergenceReadmissionTerminalRecovery,
    WorthQueryDirectConvergenceReadmissionYieldReassemblyRecovery,
    WorthQueryDirectConvergenceYieldReassembled, WorthQueryDirectConvergenceYieldReassemblyOutcome,
    WorthQueryReadmittedDirectConvergenceIteration,
};

pub type WorthQueryYieldedDirectConvergenceIteration = YieldedConvergenceIteration<Direct>;
pub type WorthQueryDeniedDirectConvergenceYield = yield_iteration::ConvergenceYieldDenied<Direct>;
pub type WorthQueryDirectConvergenceYieldOutcome = yield_iteration::ConvergenceYieldOutcome<Direct>;
pub type WorthQueryDirectConvergenceYieldCleanupOutcome =
    yield_cleanup::DirectConvergenceYieldCleanupOutcome;
pub type WorthQueryDirectConvergenceYieldCleanupReceipt =
    yield_cleanup::ConvergenceYieldReceipt<Direct, yield_cleanup::NormalCleanup>;
pub type WorthQueryDirectConvergenceYieldRecoveryRequired =
    yield_recovery::ConvergenceYieldRecovery<Direct>;
pub type WorthQueryDirectConvergenceYieldRunningRecovery =
    yield_recovery::YieldRunningRecovery<Direct>;
pub type WorthQueryDirectConvergenceYieldTerminalCleanupRequired =
    yield_recovery::YieldTerminalCleanup<Direct>;
pub type WorthQueryDirectConvergenceYieldRecoveryCleanupReceipt =
    yield_cleanup::ConvergenceYieldReceipt<Direct, yield_cleanup::RecoveryCleanup>;

impl YieldLane for Direct {
    type Denial = WorthQueryDirectYieldDenied;

    fn yield_managed(
        paused: PausedGraphExecution<Self>,
    ) -> WorthQueryYieldOutcome<WorthQueryYieldedDirectRun, Self::Denial, Self::Recovery> {
        paused.yield_run()
    }

    fn into_paused(denial: Self::Denial) -> PausedGraphExecution<Self> {
        denial.into_paused()
    }
}

impl YieldRecoveryLane for Direct {
    type Recovery = WorthQueryDirectYieldRecoveryRequired;

    fn running_attempt_recoverable(recovery: &Self::Recovery) -> bool {
        recovery.running_attempt_recoverable()
    }

    fn resume(recovery: Self::Recovery) -> Result<PausedGraphExecution<Self>, Self::Recovery> {
        recovery.into_paused()
    }
}

impl WorthQueryDirectConvergenceYieldTerminalCleanupRequired {
    pub fn finish(
        self,
    ) -> Result<
        WorthQueryDirectConvergenceYieldRecoveryCleanupReceipt,
        WorthQueryDirectConvergenceYieldRunningRecovery,
    > {
        self.finish_recovery(yield_recovery::finish_direct_recovery)
    }
}
