//! A scoped same-basis loan from an owned session.

use crate::session::WorthQueryReadDenial;
use std::sync::Arc;
use worth_query_declaration::facade::application_schema::fragment::RecordSelection;
use worth_query_execution::facade::primary_graph::WorthQuerySessionReading;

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
        self.try_with_session(|session| session.snapshot(body))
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
        self.try_with_session(|session| session.snapshot_at_head(expected, body))
    }
    /// Retains a read basis across owned session calls.
    pub fn pin_snapshot(
        &self,
    ) -> Result<
        WorthQueryOwnedSessionSnapshot<S, P>,
        WorthQueryOwnedSessionDenial<WorthQuerySessionSnapshotDenial>,
    > {
        self.try_with_session(|session| {
            session.pin_snapshot().map(|snapshot| self.retain(snapshot))
        })
    }

    /// Retains the read basis only when the caller may see the expected head.
    pub fn pin_snapshot_at_head(
        &self,
        expected: UndoHeadToken,
    ) -> Result<
        WorthQueryOwnedSessionSnapshot<S, P>,
        WorthQueryOwnedSessionDenial<WorthQuerySnapshotAtHeadDenial>,
    >
    where
        P: crate::program::InstallableProgram<Schema = S>,
    {
        self.try_with_session(|session| {
            session
                .pin_snapshot_at_head(expected)
                .map(|snapshot| self.retain(snapshot))
        })
    }

    fn retain(
        &self,
        snapshot: WorthQuerySessionSnapshot<'_, '_, S, P>,
    ) -> WorthQueryOwnedSessionSnapshot<S, P> {
        let mut session = self.clone();
        session.settings.branch = snapshot.session.branch();
        session.settings.follows_workspace = false;
        WorthQueryOwnedSessionSnapshot {
            session,
            observation: snapshot.observation,
        }
    }
}

/// A basis retained across calls to an owned session. Each read lends the Home
/// and uses the same admission as a borrowed snapshot.
#[must_use = "a snapshot pins its basis until dropped"]
pub struct WorthQueryOwnedSessionSnapshot<S: ApplicationSchema, P> {
    session: WorthQueryOwnedSession<S, P>,
    observation:
        worth_query_publication::facade::application_entry::WorthQueryApplicationReadObservation,
}

impl<S, P> WorthQueryOwnedSessionSnapshot<S, P>
where
    S: ApplicationSchema + 'static,
    P: ApplicationProgramDefinition<S> + 'static,
{
    pub fn read<R>(
        &self,
        root: &<R::Root as RecordSelection>::Value,
        parameters: &R::Parameters,
    ) -> Result<Arc<R::Value>, WorthQueryOwnedSessionDenial<WorthQueryReadDenial<R::Stopped>>>
    where
        R: WorthQuerySessionReading<S>,
        R::Parameters: serde::Serialize,
        R::Value: Send + Sync + 'static,
        <R::Root as RecordSelection>::Value: Clone,
    {
        self.session.try_with_session(|session| {
            session.read_on::<R>(Some(&self.observation), root, parameters)
        })
    }
}
