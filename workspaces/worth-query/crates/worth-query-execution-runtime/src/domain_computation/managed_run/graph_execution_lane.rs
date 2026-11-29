//! Graph work whose completion and yield products differ by lane.

use super::paused_graph_execution::PausedGraphExecution;
use super::run::{ManagedRunLane, RunningRun};
use crate::domain_computation::{
    WorthQueryBoundGraphExecutionReceipt, WorthQueryGraphProviderStepReport,
};

pub trait GraphExecutionLane: ManagedRunLane {
    type Completion;
    type YieldOutcome;

    fn record_report(running: &mut RunningRun<Self>, report: &WorthQueryGraphProviderStepReport);
    fn completed(
        running: RunningRun<Self>,
        receipt: WorthQueryBoundGraphExecutionReceipt,
    ) -> Self::Completion;
    fn yield_run(paused: PausedGraphExecution<Self>) -> Self::YieldOutcome;
}
