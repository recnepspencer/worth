//! A scoped same-basis loan from an owned session.

use crate::application_home::WorthQueryApplicationHome;
use crate::session::{home_access::SessionHome, WorthQueryHostSession, WorthQueryReadDenial};
use std::sync::Arc;
use worth_query_declaration::facade::application_schema::fragment::RecordSelection;
use worth_query_execution::facade::primary_graph::WorthQuerySessionReading;
use worth_query_publication::facade::{
    application_entry::WorthQueryApplicationRequestQueryDenial,
    domain_computation::WorthQueryPublishedApplicationResult,
};

use super::{WorthQueryOwnedSession, WorthQueryOwnedSessionDenial};
use crate::session::execution::pin::{MutationDenial, MutationResult};
use crate::session::{
    snapshot::{disclosed_snapshot_head, WorthQuerySnapshotAtHeadDenial},
    UndoDenial, UndoHeadToken, WorthQuerySessionQuery, WorthQuerySessionSnapshot,
    WorthQuerySessionSnapshotDenial,
};
use crate::session::{
    WorthQueryAutoIdempotencyKey, WorthQuerySessionCommit, WorthQuerySessionRunAndPinDenial,
};
use worth_query_declaration::facade::{
    application_operation::{
        ApplicationMutationBinding, ApplicationMutationIntent, ApplicationMutationScopeResolution,
        BranchedMutationBinding, NoApplicationMutationSource,
    },
    application_program::ApplicationProgramDefinition,
    application_schema::ApplicationSchema,
};

type OwnedRunAndPin<S, P, Intent> = Result<
    (
        WorthQuerySessionCommit<MutationResult<S, Intent>>,
        WorthQueryOwnedSessionSnapshot<S, P>,
    ),
    WorthQueryOwnedSessionDenial<
        WorthQuerySessionRunAndPinDenial<MutationDenial<S, Intent>, MutationResult<S, Intent>>,
    >,
>;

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

    /// Commits and retains the exact successor beyond this session call.
    pub fn run_and_pin<Intent>(&self, intent: Intent) -> OwnedRunAndPin<S, P, Intent>
    where
        Intent: ApplicationMutationIntent<S> + Clone + Send + Sync,
        Intent::Binding:
            BranchedMutationBinding<S, SourceExpectation = NoApplicationMutationSource>,
        <Intent::Binding as ApplicationMutationBinding<S>>::Input: Clone + Send + Sync,
        <Intent::Binding as ApplicationMutationBinding<S>>::IdempotencyKey:
            WorthQueryAutoIdempotencyKey,
        <Intent::Binding as ApplicationMutationBinding<S>>::ScopeBinding:
            ApplicationMutationScopeResolution<
                S,
                <Intent::Binding as ApplicationMutationBinding<S>>::PrincipalIdentity,
            >,
    {
        self.try_with_session(|session| {
            let (commit, snapshot) = session.run_and_pin(intent)?;
            Ok((commit, self.retain(snapshot)))
        })
    }

    pub(in crate::session) fn retain(
        &self,
        snapshot: WorthQuerySessionSnapshot<'_, '_, S, P>,
    ) -> WorthQueryOwnedSessionSnapshot<S, P> {
        let mut session = self.clone();
        session.settings.branch = snapshot.session.branch();
        session.settings.follows_workspace = false;
        WorthQueryOwnedSessionSnapshot {
            session,
            observation: snapshot.observation,
            pinned_serving_head: snapshot.pinned_serving_head,
            frontier: snapshot.frontier,
            home: snapshot
                .session
                .home
                .home()
                .map(WorthQueryApplicationHome::retain_owned_loan),
        }
    }
}

/// A basis retained across calls to an owned session. The pin keeps the
/// Home's close loan until drop. Each read admits the principal afresh.
#[must_use = "a snapshot pins its basis until dropped"]
pub struct WorthQueryOwnedSessionSnapshot<S: ApplicationSchema, P> {
    session: WorthQueryOwnedSession<S, P>,
    observation:
        worth_query_publication::facade::application_entry::WorthQueryApplicationReadObservation,
    pinned_serving_head: bool,
    frontier: Option<worth_runtime_world::facade::PinnedFrontierLease>,
    // Drops after the observation, so close cannot get ahead of basis release.
    home: Option<WorthQueryApplicationHome<S, P>>,
}

impl<S, P> WorthQueryOwnedSessionSnapshot<S, P>
where
    S: ApplicationSchema + 'static,
    P: ApplicationProgramDefinition<S> + 'static,
{
    /// The exact composite revision retained by this snapshot.
    pub fn selected_commit(&self) -> &worth_runtime_world::facade::CompositeCommitIdentity {
        self.observation.selected_commit()
    }

    /// The exact head pinned by this snapshot, with current branch-read disclosure.
    /// Historical snapshots selected by commit return `None`.
    #[expect(clippy::result_large_err, reason = "Matches the borrowed snapshot API")]
    pub fn head_token(&self) -> Result<Option<UndoHeadToken>, UndoDenial>
    where
        P: crate::program::InstallableProgram<Schema = S>,
    {
        self.with_session(|session| {
            disclosed_snapshot_head(session, &self.observation, self.pinned_serving_head)
        })
        .map_err(|denial| match denial {
            WorthQueryOwnedSessionDenial::HomeClosed => UndoDenial::HomeClosed,
            WorthQueryOwnedSessionDenial::Denied(cause) => cause,
        })
    }

    /// The durable Directory frontier acquired by `run_and_pin`, when present.
    pub fn frontier_pin_id(&self) -> Option<worth_runtime_world::facade::PinId> {
        self.frontier
            .as_ref()
            .map(worth_runtime_world::facade::PinnedFrontierLease::pin_id)
    }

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
        self.with_session(|session| session.read_on::<R>(Some(&self.observation), root, parameters))
    }

    /// Runs a typed query at the retained basis. Each call admits disclosure.
    pub fn query<Intent: WorthQuerySessionQuery<S>>(
        &self,
        intent: Intent,
    ) -> Result<
        Vec<Intent::Row>,
        WorthQueryOwnedSessionDenial<WorthQueryApplicationRequestQueryDenial>,
    > {
        self.with_session(|session| {
            intent
                .execute_in_session(session, Some(&self.observation), None, None)
                .map(WorthQueryPublishedApplicationResult::into_rows)
        })
    }

    fn with_session<T, D>(
        &self,
        body: impl FnOnce(&WorthQueryHostSession<'_, S, P>) -> Result<T, D>,
    ) -> Result<T, WorthQueryOwnedSessionDenial<D>> {
        if let Some(home) = &self.home {
            let session = WorthQueryHostSession {
                home: SessionHome::of_home(home),
                settings: self.session.settings.clone(),
            };
            return body(&session).map_err(WorthQueryOwnedSessionDenial::Denied);
        }
        self.session.try_with_session(body)
    }
}
