//! Workflow vocabulary borrowed from this session's own runtime.
use super::WorthQueryHostSession;

mod birth;
mod operation;
pub use birth::{WorthQuerySessionWorkflowBirth, WorthQuerySessionWorkflowBirthDenial};
pub use operation::WorthQuerySessionWorkflowOperationDenial;
use worth_execution::ExecutionAllocationPolicy;
use worth_query_declaration::facade::{
    application_program::ApplicationWorkflowSpec, application_schema::ApplicationSchema,
};
use worth_query_execution::facade::{
    application_contribution::{WorthQueryAdvancementDenial, WorthQueryAdvancementPhase},
    application_installation::WorthQueryWorkflowVocabulary,
};
use worth_query_publication::facade::application_entry::WorthQueryApplicationRequest;

impl<Schema: ApplicationSchema + 'static, Program> WorthQueryHostSession<'_, Schema, Program> {
    /// Look up the workflow vocabulary for a session request or pinned snapshot.
    pub fn workflow_vocabulary<Spec: ApplicationWorkflowSpec<Schema = Schema>>(
        &self,
    ) -> Option<WorthQueryWorkflowVocabulary<'_, Schema, Spec>> {
        self.workflows().vocabulary()
    }
}

/// Typed workflow vocabulary and operation entry for the Session's installation.
pub struct SessionWorkflows<'call, 'home, Schema: ApplicationSchema, Program> {
    session: &'call WorthQueryHostSession<'home, Schema, Program>,
}

impl<'home, Schema: ApplicationSchema, Program> WorthQueryHostSession<'home, Schema, Program> {
    pub fn workflows(&self) -> SessionWorkflows<'_, 'home, Schema, Program> {
        SessionWorkflows { session: self }
    }
}

impl<'home, Schema: ApplicationSchema + 'static, Program>
    SessionWorkflows<'_, 'home, Schema, Program>
{
    pub fn vocabulary<Spec: ApplicationWorkflowSpec<Schema = Schema>>(
        &self,
    ) -> Option<WorthQueryWorkflowVocabulary<'home, Schema, Spec>> {
        self.session.home.runtime().workflow_vocabulary()
    }
}

impl<Schema: ApplicationSchema, Program> SessionWorkflows<'_, '_, Schema, Program> {
    /// Admit one funded workflow request for inspection, proposal, or control.
    /// Every transition uses the installed workflow and the Session's branch.
    pub fn with_request<R>(
        &self,
        call: impl FnOnce(
            WorthQueryApplicationRequest<'_, '_, '_, Schema>,
            &WorthQueryAdvancementPhase<'_>,
        ) -> R,
    ) -> Result<R, WorthQueryAdvancementDenial> {
        let scope = self.session.fresh_scope();
        let principal = self.session.call_principal();
        let lease = self.session.open_lease(&scope)?;
        self.session
            .home
            .graph_runtime()
            .with_funded_application_completion(
                &scope,
                ExecutionAllocationPolicy::Execution(&lease),
                |phase| call(self.session.request_as(&principal, &scope), &phase),
            )
    }
}
