#[path = "direct_graph_completion.rs"]
mod completion;

pub use completion::WorthQueryCompletedDirectEvidenceOwner;
pub use completion::WorthQueryCompletedDirectGraphExecution;

struct WorthQueryDirectGraphCompletionPermit {
    _owner: (),
}

impl WorthQueryDirectGraphCompletionPermit {
    fn mint() -> Self {
        Self { _owner: () }
    }
}

use super::graph_execution::{ActiveGraphExecution, GraphStep};
use super::graph_execution_lane::GraphExecutionLane;
use super::paused_graph_execution::PausedGraphExecution;
use super::run::RunningRun;
use crate::domain_computation::{
    WorthQueryBoundGraphExecutionReceipt, WorthQueryGraphProviderStepReport,
};

use super::execution_lane::Direct;
use super::WorthQueryDirectYieldOutcome;

pub type WorthQueryActiveDirectGraphExecution = ActiveGraphExecution<Direct>;
pub type WorthQueryPausedDirectGraphExecution = PausedGraphExecution<Direct>;
pub type WorthQueryDirectGraphStepOutcome = GraphStep<Direct>;

impl GraphExecutionLane for Direct {
    type Completion = WorthQueryCompletedDirectGraphExecution;
    type YieldOutcome = WorthQueryDirectYieldOutcome;

    fn record_report(running: &mut RunningRun<Self>, report: &WorthQueryGraphProviderStepReport) {
        running.provider_work_mut().admit_step(report);
    }

    fn completed(
        running: RunningRun<Self>,
        receipt: WorthQueryBoundGraphExecutionReceipt,
    ) -> Self::Completion {
        WorthQueryCompletedDirectGraphExecution::new(
            running,
            receipt,
            WorthQueryDirectGraphCompletionPermit::mint(),
        )
    }

    fn yield_run(paused: PausedGraphExecution<Self>) -> Self::YieldOutcome {
        super::direct_yield_transition::yield_direct_run(paused)
    }
}

mod court_doors_for_test;
