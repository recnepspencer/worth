//! Fixture custody follows the owned epoch association.
use super::*;

impl WorthQueryStartedWorkflowConvergenceIteration {
    pub fn fixture_phase<'scope>(
        &self,
        host: &crate::domain_computation::primary_graph::TestHostRequest<'scope>,
    ) -> crate::domain_computation::primary_graph::application_contribution::request_execution::advancement::phase_custody::WorthQueryAdvancementPhase<'scope>{
        self.association.fixture_phase(host)
    }
}

impl WorthQueryPausedWorkflowConvergenceIteration {
    pub fn fixture_phase<'scope>(
        &self,
        host: &crate::domain_computation::primary_graph::TestHostRequest<'scope>,
    ) -> crate::domain_computation::primary_graph::application_contribution::request_execution::advancement::phase_custody::WorthQueryAdvancementPhase<'scope>{
        self.association.fixture_phase(host)
    }
}

mod court_doors_for_test;
