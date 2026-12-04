//! Sealed test doors over this module's private members.
use super::*;

impl WorthQueryPausedWorkflowConvergenceIteration {
    #[doc(hidden)]
    pub fn fixture_phase_for_test<'scope>(
        &self,
        host: &crate::domain_computation::primary_graph::TestHostRequest<'scope>,
    ) -> crate::domain_computation::primary_graph::application_contribution::request_execution::advancement::phase_custody::WorthQueryAdvancementPhase<'scope>{
        Self::fixture_phase(self, host)
    }
}

impl WorthQueryStartedWorkflowConvergenceIteration {
    #[doc(hidden)]
    pub fn fixture_phase_for_test<'scope>(
        &self,
        host: &crate::domain_computation::primary_graph::TestHostRequest<'scope>,
    ) -> crate::domain_computation::primary_graph::application_contribution::request_execution::advancement::phase_custody::WorthQueryAdvancementPhase<'scope>{
        Self::fixture_phase(self, host)
    }
}
