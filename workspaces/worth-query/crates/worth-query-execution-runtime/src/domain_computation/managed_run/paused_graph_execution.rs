use super::graph_execution::{ActiveGraphExecution, GraphStep};
use super::graph_execution_lane::GraphExecutionLane;

#[must_use = "paused graph execution must be advanced, yielded, or explicitly abandoned"]
pub struct PausedGraphExecution<Lane: GraphExecutionLane> {
    pub(in crate::domain_computation::managed_run) active: ActiveGraphExecution<Lane>,
    pub(in crate::domain_computation::managed_run) safe_point:
        super::yield_eligibility::WorthQueryManagedYieldSafePoint,
}

impl<Lane: GraphExecutionLane> PausedGraphExecution<Lane> {
    pub fn run_identity(&self) -> &str {
        self.active.run_identity()
    }

    pub fn advance(
        self,
        execution: &crate::domain_computation::primary_graph::application_contribution::request_execution::advancement::phase_custody::WorthQueryAdvancementPhase<'_>,
    ) -> GraphStep<Lane> {
        self.active.advance(execution)
    }

    pub fn yield_run(self) -> Lane::YieldOutcome {
        Lane::yield_run(self)
    }

    pub fn abandon(self) -> GraphStep<Lane> {
        self.active.abandon()
    }
}
