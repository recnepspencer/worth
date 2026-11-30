//! World access funded by the caller's session instead of a raw execution request.

use std::sync::Arc;

use worth_execution::ExecutionRequest;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::application_contribution::WorthQueryAdvancementDenial;

use super::WorthQueryApplicationHome;
use crate::session::WorthQueryHostSession;

/// Why a session-funded Home access stopped.
#[derive(Debug)]
pub enum HomeWorldAccessDenial<Denied> {
    /// The session belongs to another Home, or acts in an environment fork.
    ForeignSession,
    /// The session's policy, deadline or cancellation refused funding.
    Execution(WorthQueryAdvancementDenial),
    /// The World owner refused the funded access.
    World(Denied),
}

impl<Schema: ApplicationSchema, Program> WorthQueryApplicationHome<Schema, Program> {
    /// Runs `access` under one lease of `session`'s policy, deadline,
    /// cancellation and work ledger.
    pub(super) fn access_world_with<Value, Denied>(
        &self,
        session: &WorthQueryHostSession<'_, Schema, Program>,
        access: impl FnOnce(&ExecutionRequest<'_, '_>) -> Result<Value, Denied>,
    ) -> Result<Value, HomeWorldAccessDenial<Denied>> {
        let own = session
            .home()
            .is_some_and(|home| Arc::ptr_eq(&home.owned, &self.owned));
        if !own {
            return Err(HomeWorldAccessDenial::ForeignSession);
        }
        let lease = session
            .open_lease(&session.fresh_scope())
            .map_err(HomeWorldAccessDenial::Execution)?;
        access(&ExecutionRequest::leased(&lease)).map_err(HomeWorldAccessDenial::World)
    }
}

worth_query_admission::query_denial_report!(
    impl [Denied: worth_execution::report::Reportable]
    HomeWorldAccessDenial<Denied>,
    "query.host.world_access", "The Home could not serve the session's World access.",
    match {
        Self::ForeignSession => (InvalidInput),
        Self::Execution(cause) => (from cause),
        Self::World(cause) => (from cause),
    }
);
