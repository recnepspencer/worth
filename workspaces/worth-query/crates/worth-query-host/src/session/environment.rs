//! A Session that acts in an environment fork.
use worth_query_admission::facade::authenticated_principal::{
    WorthQueryAuthenticatedExternalPrincipal, WorthQueryRequestScope,
};
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::product::WorthQueryProductBranch;

use super::{lease, SessionHome, SessionSettings, WorthQueryHostSession};

impl<'home, Schema: ApplicationSchema, Program> WorthQueryHostSession<'home, Schema, Program> {
    /// A session on the fork's `branch`, under `scope`'s deadline and
    /// cancellation.
    pub(crate) fn in_environment(
        home: SessionHome<'home, Schema, Program>,
        principal: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        scope: &WorthQueryRequestScope,
        branch: WorthQueryProductBranch,
    ) -> Self {
        let policy =
            lease::default_session_policy(home.graph_runtime().installed_execution_policy());
        let mut settings = SessionSettings::new(principal.clone(), branch, policy);
        settings.follows_workspace = false;
        settings.deadline = scope
            .deadline()
            .and_then(|deadline| deadline.instant_on(scope.clock()));
        settings.cancellation = Some(scope.cancellation().clone());
        Self { home, settings }
    }
}
