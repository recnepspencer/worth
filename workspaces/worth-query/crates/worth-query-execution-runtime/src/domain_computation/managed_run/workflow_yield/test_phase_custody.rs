//! A fresh fixture host borrows the yielded run's retained source identity.
use super::*;
impl WorthQueryYieldedWorkflowRun {
    pub fn fixture_phase<'scope>(
        &self,
        host: &crate::domain_computation::primary_graph::TestHostRequest<'scope>,
    ) -> crate::domain_computation::primary_graph::application_contribution::request_execution::advancement::phase_custody::WorthQueryAdvancementPhase<'scope>{
        host.phase_for_managed(&self.relational_basis)
    }
}

#[path = "test_phase_custody_court_doors_for_test.rs"]
mod court_doors_for_test;
