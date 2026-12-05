//! `session.read::<R>(&root, &parameters)`: a derived answer over the branch
//! head, admitted on every call and kept by the Home when the reading asks.
//!
//! The reading observes under a read loan that ends before it computes, so a
//! long computation blocks no commit.
//!
//! ```text
//! let mesh = session.read::<BodyDisplay>(&body_id, &tolerance)?;
//! ```
use std::sync::Arc;

use serde::Serialize;
use worth_query_declaration::facade::{
    application_program::ApplicationProgramDefinition,
    application_schema::{fragment::RecordSelection, ApplicationSchema},
};
use worth_query_execution::facade::{
    application_contribution::WorthQueryAdvancementDenial,
    primary_graph::{
        WorthQuerySessionReading, WorthQuerySessionReadingDenial, WorthQuerySignalReadingAnswer,
        WorthQuerySignalReadingRequest, WorthQuerySignalReadingReuse,
    },
};

use worth_query_publication::facade::application_entry::WorthQueryApplicationReadObservation;

use crate::application_home::reading_cache::DirectoryReadingCache;

use super::{
    WorthQueryHostSession, WorthQueryOwnedSession, WorthQueryOwnedSessionDenial,
    WorthQuerySessionSnapshot,
};

/// Why a reading was not answered. Nothing was kept or written.
#[derive(Debug)]
pub enum WorthQueryReadDenial<Stopped> {
    /// The session's execution policy refused to fund the read.
    ExecutionRequest(WorthQueryAdvancementDenial),
    /// The read itself refused: see the typed cause.
    Reading(WorthQuerySessionReadingDenial<Stopped>),
}

worth_query_admission::query_denial_report!(
    impl [Stopped: std::fmt::Debug + Send + Sync + 'static] WorthQueryReadDenial<Stopped>,
    "query.host.session.read", "The session could not answer the reading.",
    match {
        Self::ExecutionRequest(cause) => (from cause),
        Self::Reading(cause) => (from cause),
    }
);

impl<Schema: ApplicationSchema, Program> WorthQueryHostSession<'_, Schema, Program> {
    pub(crate) fn read_signal<R>(
        &self,
        root: &<R::Root as RecordSelection>::Value,
        reuse: WorthQuerySignalReadingReuse<'_>,
    ) -> Result<WorthQuerySignalReadingAnswer<R::Value>, WorthQueryReadDenial<R::Stopped>>
    where
        R: WorthQuerySessionReading<Schema, Parameters = ()>,
        R::Value: Send + Sync + 'static,
        <R::Root as RecordSelection>::Value: Clone,
    {
        let scope = self.fresh_scope();
        let principal = self.call_principal();
        let request = self.request_as(&principal, &scope);
        let cache = DirectoryReadingCache::for_home(self.home.home());
        self.with_funded_read(&scope, false, |phase| {
            request.read_installed_signal::<R>(
                &phase,
                root,
                WorthQuerySignalReadingRequest {
                    cache: &cache,
                    reuse,
                },
            )
        })
        .map_err(WorthQueryReadDenial::ExecutionRequest)?
        .map_err(WorthQueryReadDenial::Reading)
    }

    /// The answer of installed reading `R` rooted at `root`.
    ///
    /// The session's principal is admitted first, whether or not the answer
    /// is kept. Signal readings can reuse the Home's Directory pages.
    pub fn read<R>(
        &self,
        root: &<R::Root as RecordSelection>::Value,
        parameters: &R::Parameters,
    ) -> Result<Arc<R::Value>, WorthQueryReadDenial<R::Stopped>>
    where
        R: WorthQuerySessionReading<Schema>,
        R::Parameters: Serialize,
        R::Value: Send + Sync + 'static,
        <R::Root as RecordSelection>::Value: Clone,
    {
        self.read_on::<R>(None, root, parameters)
    }

    pub(super) fn read_on<R>(
        &self,
        observation: Option<&WorthQueryApplicationReadObservation>,
        root: &<R::Root as RecordSelection>::Value,
        parameters: &R::Parameters,
    ) -> Result<Arc<R::Value>, WorthQueryReadDenial<R::Stopped>>
    where
        R: WorthQuerySessionReading<Schema>,
        R::Parameters: Serialize,
        R::Value: Send + Sync + 'static,
        <R::Root as RecordSelection>::Value: Clone,
    {
        let scope = self.fresh_scope();
        let principal = self.call_principal();
        let request = self.request_as(&principal, &scope);
        let cache = DirectoryReadingCache::for_home(self.home.home());
        let overlay = (observation.is_none() && R::SIGNAL_TOPOLOGY.is_some()).then_some(
            WorthQuerySignalReadingRequest {
                cache: &cache,
                reuse: WorthQuerySignalReadingReuse::Standalone,
            },
        );
        self.with_funded_read(&scope, observation.is_some(), |phase| {
            request.read_installed_reading::<R>(&phase, observation, root, parameters, overlay)
        })
        .map_err(WorthQueryReadDenial::ExecutionRequest)?
        .map_err(WorthQueryReadDenial::Reading)
    }
}

impl<Schema: ApplicationSchema, Program> WorthQuerySessionSnapshot<'_, '_, Schema, Program> {
    /// Answers reading `R` at [the pinned commit](Self::selected_commit).
    /// Each call authorizes its own reading at the branch head.
    pub fn read<R>(
        &self,
        root: &<R::Root as RecordSelection>::Value,
        parameters: &R::Parameters,
    ) -> Result<Arc<R::Value>, WorthQueryReadDenial<R::Stopped>>
    where
        R: WorthQuerySessionReading<Schema>,
        R::Parameters: Serialize,
        R::Value: Send + Sync + 'static,
        <R::Root as RecordSelection>::Value: Clone,
    {
        self.session
            .read_on::<R>(Some(&self.observation), root, parameters)
    }
}

impl<Schema, Program> WorthQueryOwnedSession<Schema, Program>
where
    Schema: ApplicationSchema + 'static,
    Program: ApplicationProgramDefinition<Schema> + 'static,
{
    /// [`WorthQueryHostSession::read`]; refuses `HomeClosed` once it closed.
    pub fn read<R>(
        &self,
        root: &<R::Root as RecordSelection>::Value,
        parameters: &R::Parameters,
    ) -> Result<Arc<R::Value>, WorthQueryOwnedSessionDenial<WorthQueryReadDenial<R::Stopped>>>
    where
        R: WorthQuerySessionReading<Schema>,
        R::Parameters: Serialize,
        R::Value: Send + Sync + 'static,
        <R::Root as RecordSelection>::Value: Clone,
    {
        self.try_with_session(|session| session.read::<R>(root, parameters))
    }
}
