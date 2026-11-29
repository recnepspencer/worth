#[path = "workflow_graph_step_outcome.rs"]
mod step_outcome;

pub use step_outcome::WorthQueryCompletedWorkflowEvidenceOwner;
pub use step_outcome::WorthQueryCompletedWorkflowGraphExecution;

struct WorthQueryWorkflowGraphCompletionPermit {
    _owner: (),
}

impl WorthQueryWorkflowGraphCompletionPermit {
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

use super::execution_lane::Workflow;
use super::WorthQueryWorkflowYieldOutcome;

pub type WorthQueryActiveWorkflowGraphExecution = ActiveGraphExecution<Workflow>;
pub type WorthQueryPausedWorkflowGraphExecution = PausedGraphExecution<Workflow>;
pub type WorthQueryWorkflowGraphStepOutcome = GraphStep<Workflow>;

impl GraphExecutionLane for Workflow {
    type Completion = WorthQueryCompletedWorkflowGraphExecution;
    type YieldOutcome = WorthQueryWorkflowYieldOutcome;

    fn record_report(running: &mut RunningRun<Self>, report: &WorthQueryGraphProviderStepReport) {
        running.record_provider_step_report(report);
    }

    fn completed(
        running: RunningRun<Self>,
        receipt: WorthQueryBoundGraphExecutionReceipt,
    ) -> Self::Completion {
        WorthQueryCompletedWorkflowGraphExecution::new(
            running,
            receipt,
            WorthQueryWorkflowGraphCompletionPermit::mint(),
        )
    }

    fn yield_run(paused: PausedGraphExecution<Self>) -> Self::YieldOutcome {
        super::workflow_yield_transition::yield_workflow_run(paused)
    }
}

impl WorthQueryActiveWorkflowGraphExecution {
    pub fn artifact_evidence(
        &self,
    ) -> crate::domain_computation::artifact_owner::WorthQueryWorkflowArtifactRegistryEvidence {
        self.running.artifact_registry_evidence()
    }

    pub fn artifacts(&self) -> super::WorthQueryManagedWorkflowArtifactAuthority<'_> {
        self.running.artifacts()
    }
}
