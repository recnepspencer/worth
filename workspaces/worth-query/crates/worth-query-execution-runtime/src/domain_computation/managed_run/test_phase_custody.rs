//! Fixture phases use the retained state's actual installed observation.
use super::*;
use crate::domain_computation::primary_graph::TestHostRequest;
use crate::domain_computation::primary_graph::application_contribution::request_execution::advancement::phase_custody::WorthQueryAdvancementPhase;

impl WorthQueryRunningDirectRun {
    pub(crate) fn fixture_phase<'scope>(
        &self,
        host: &TestHostRequest<'scope>,
    ) -> WorthQueryAdvancementPhase<'scope> {
        host.phase_for_managed(&self.relational_basis)
    }
}

impl WorthQueryActiveDirectGraphExecution {
    pub fn fixture_phase<'scope>(
        &self,
        host: &TestHostRequest<'scope>,
    ) -> WorthQueryAdvancementPhase<'scope> {
        host.phase_for_managed(&self.running.relational_basis)
    }
}

impl WorthQueryPausedDirectGraphExecution {
    pub fn fixture_phase<'scope>(
        &self,
        host: &TestHostRequest<'scope>,
    ) -> WorthQueryAdvancementPhase<'scope> {
        host.phase_for_managed(&self.active.running.relational_basis)
    }
}

impl WorthQueryRunningWorkflow {
    pub(crate) fn fixture_phase<'scope>(
        &self,
        host: &TestHostRequest<'scope>,
    ) -> WorthQueryAdvancementPhase<'scope> {
        host.phase_for_managed(self.relational_basis())
    }
}

impl WorthQueryActiveWorkflowGraphExecution {
    pub fn fixture_phase<'scope>(
        &self,
        host: &TestHostRequest<'scope>,
    ) -> WorthQueryAdvancementPhase<'scope> {
        host.phase_for_managed(self.running.relational_basis())
    }
}

impl WorthQueryPausedWorkflowGraphExecution {
    pub fn fixture_phase<'scope>(
        &self,
        host: &TestHostRequest<'scope>,
    ) -> WorthQueryAdvancementPhase<'scope> {
        host.phase_for_managed(self.active.running.relational_basis())
    }
}

mod court_doors_for_test;
