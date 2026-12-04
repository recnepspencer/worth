//! Sealed test doors over this module's private members.
use super::*;

impl WorthQueryPausedWorkflowConvergenceIteration {
    #[doc(hidden)]
    pub fn fixture_phase_for_test<'scope>(
        &self,
        host: &crate::domain_computation::primary_graph::TestHostRequest<'scope>,
    ) -> crate::advancement_phase::WorthQueryAdvancementPhase<'scope> {
        Self::fixture_phase(self, host)
    }
}

impl WorthQueryStartedWorkflowConvergenceIteration {
    #[doc(hidden)]
    pub fn fixture_phase_for_test<'scope>(
        &self,
        host: &crate::domain_computation::primary_graph::TestHostRequest<'scope>,
    ) -> crate::advancement_phase::WorthQueryAdvancementPhase<'scope> {
        Self::fixture_phase(self, host)
    }
}
