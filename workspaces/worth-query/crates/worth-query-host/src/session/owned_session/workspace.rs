//! Workspace inspection for an owned session that lends its Home per call.
use worth_query_declaration::facade::{
    application_program::ApplicationProgramDefinition, application_schema::ApplicationSchema,
};
use worth_query_execution::facade::product::WorthQueryProductBranch;

use super::WorthQueryOwnedSession;
use crate::session::workspace::SessionWorkspaceDenial;

/// [`SessionWorkspace`](crate::session::workspace::SessionWorkspace) for an owned session.
#[cfg_attr(
    feature = "gestures-undo",
    doc = "Start a new gesture with [`WorthQueryOwnedSession::begin_gesture`]."
)]
pub struct OwnedSessionWorkspace<'session, Schema: ApplicationSchema, Program> {
    session: &'session WorthQueryOwnedSession<Schema, Program>,
}

impl<Schema, Program> WorthQueryOwnedSession<Schema, Program>
where
    Schema: ApplicationSchema + 'static,
    Program: ApplicationProgramDefinition<Schema> + 'static,
{
    pub fn workspace(&self) -> OwnedSessionWorkspace<'_, Schema, Program> {
        OwnedSessionWorkspace { session: self }
    }
}

impl<Schema, Program> OwnedSessionWorkspace<'_, Schema, Program>
where
    Schema: ApplicationSchema + 'static,
    Program: ApplicationProgramDefinition<Schema> + 'static,
{
    /// [`SessionWorkspace::unsettled_gestures`](crate::session::workspace::SessionWorkspace::unsettled_gestures).
    pub fn unsettled_gestures(
        &self,
    ) -> Result<Vec<WorthQueryProductBranch>, SessionWorkspaceDenial> {
        self.session
            .with_session(|session| session.workspace().unsettled_gestures())
            .unwrap_or(Err(SessionWorkspaceDenial::HomeClosed))
    }
}
