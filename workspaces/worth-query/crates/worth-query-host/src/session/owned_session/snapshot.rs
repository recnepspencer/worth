//! A scoped same-basis loan from an owned session.

use super::{WorthQueryOwnedSession, WorthQueryOwnedSessionDenial};
use crate::session::{
    snapshot::WorthQuerySnapshotAtHeadDenial, UndoHeadToken, WorthQuerySessionSnapshot,
    WorthQuerySessionSnapshotDenial,
};
use worth_query_declaration::facade::{
    application_program::ApplicationProgramDefinition, application_schema::ApplicationSchema,
};

impl<S, P> WorthQueryOwnedSession<S, P>
where
    S: ApplicationSchema + 'static,
    P: ApplicationProgramDefinition<S> + 'static,
{
    /// Pins one committed basis for all reads in `body`. The pin stays
    /// within the owning Home's session loan and is released on return.
    pub fn snapshot<R>(
        &self,
        body: impl FnOnce(&WorthQuerySessionSnapshot<'_, '_, S, P>) -> R,
    ) -> Result<R, WorthQueryOwnedSessionDenial<WorthQuerySessionSnapshotDenial>> {
        self.try_with_session(|session| session.snapshot().map(|snapshot| body(&snapshot)))
    }

    /// Lends a snapshot only when its pinned head matches `expected`.
    /// If the Home closed or the pinned head differs, `body` does not run.
    pub fn snapshot_at_head<R>(
        &self,
        expected: UndoHeadToken,
        body: impl FnOnce(&WorthQuerySessionSnapshot<'_, '_, S, P>) -> R,
    ) -> Result<R, WorthQueryOwnedSessionDenial<WorthQuerySnapshotAtHeadDenial>>
    where
        P: crate::program::InstallableProgram<Schema = S>,
    {
        self.try_with_session(|session| {
            session
                .snapshot_at_head(expected)
                .map(|snapshot| body(&snapshot))
        })
    }
}
