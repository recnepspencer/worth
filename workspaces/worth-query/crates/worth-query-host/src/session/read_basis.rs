use std::sync::Arc;

use serde::Serialize;
use worth_query_declaration::facade::{
    application_program::ApplicationProgramDefinition,
    application_schema::{fragment::RecordSelection, ApplicationSchema},
};
use worth_query_execution::facade::primary_graph::WorthQuerySessionReading;
use worth_query_publication::facade::{
    application_entry::WorthQueryApplicationRequestQueryDenial,
    domain_computation::WorthQueryPublishedApplicationResult,
};

use super::{
    QueryMarker, WorthQueryHostSession, WorthQueryReadDenial, WorthQuerySessionIndexedQuery,
    WorthQuerySessionQuery, WorthQuerySessionSnapshot,
};

mod sealed {
    pub trait Sealed {}
}

/// Read from either a session's current branch head or a pinned session
/// snapshot. Each operation uses the basis and authorization of its receiver.
pub trait WorthQuerySessionReadBasis<Schema: ApplicationSchema>: sealed::Sealed {
    /// Returns the projected rows of a one-shot query.
    fn query<Intent: WorthQuerySessionQuery<Schema>>(
        &self,
        intent: Intent,
    ) -> Result<Vec<Intent::Row>, WorthQueryApplicationRequestQueryDenial> {
        self.query_result(intent)
            .map(WorthQueryPublishedApplicationResult::into_rows)
    }

    /// Retains the publication receipt and observed sources with the rows.
    fn query_result<Intent: WorthQuerySessionQuery<Schema>>(
        &self,
        intent: Intent,
    ) -> Result<
        WorthQueryPublishedApplicationResult<QueryMarker<Schema, Intent>, Intent::Row>,
        WorthQueryApplicationRequestQueryDenial,
    >;

    /// Queries a managed index. A live session can prepare it as needed.
    /// A snapshot uses the index at its pinned basis.
    fn query_indexed<Intent>(
        &self,
        intent: Intent,
    ) -> Result<Vec<Intent::Row>, WorthQueryApplicationRequestQueryDenial>
    where
        Intent: WorthQuerySessionQuery<Schema> + WorthQuerySessionIndexedQuery<Schema> + Clone;

    /// Answers an installed reading at the receiver's basis.
    fn read<R>(
        &self,
        root: &<R::Root as RecordSelection>::Value,
        parameters: &R::Parameters,
    ) -> Result<Arc<R::Value>, WorthQueryReadDenial<R::Stopped>>
    where
        R: WorthQuerySessionReading<Schema>,
        R::Parameters: Serialize,
        R::Value: Send + Sync + 'static,
        <R::Root as RecordSelection>::Value: Clone;
}

impl<S: ApplicationSchema, P> sealed::Sealed for WorthQueryHostSession<'_, S, P> {}
impl<S: ApplicationSchema, P> sealed::Sealed for WorthQuerySessionSnapshot<'_, '_, S, P> {}

impl<S: ApplicationSchema, P: ApplicationProgramDefinition<S>> WorthQuerySessionReadBasis<S>
    for WorthQueryHostSession<'_, S, P>
{
    fn query_result<I: WorthQuerySessionQuery<S>>(
        &self,
        intent: I,
    ) -> Result<
        WorthQueryPublishedApplicationResult<QueryMarker<S, I>, I::Row>,
        WorthQueryApplicationRequestQueryDenial,
    > {
        WorthQueryHostSession::query_result(self, intent)
    }

    fn query_indexed<I>(
        &self,
        intent: I,
    ) -> Result<Vec<I::Row>, WorthQueryApplicationRequestQueryDenial>
    where
        I: WorthQuerySessionQuery<S> + WorthQuerySessionIndexedQuery<S> + Clone,
    {
        WorthQueryHostSession::query_indexed(self, intent)
    }

    fn read<R>(
        &self,
        root: &<R::Root as RecordSelection>::Value,
        parameters: &R::Parameters,
    ) -> Result<Arc<R::Value>, WorthQueryReadDenial<R::Stopped>>
    where
        R: WorthQuerySessionReading<S>,
        R::Parameters: Serialize,
        R::Value: Send + Sync + 'static,
        <R::Root as RecordSelection>::Value: Clone,
    {
        WorthQueryHostSession::read::<R>(self, root, parameters)
    }
}

impl<S: ApplicationSchema, P> WorthQuerySessionReadBasis<S>
    for WorthQuerySessionSnapshot<'_, '_, S, P>
{
    fn query_result<I: WorthQuerySessionQuery<S>>(
        &self,
        intent: I,
    ) -> Result<
        WorthQueryPublishedApplicationResult<QueryMarker<S, I>, I::Row>,
        WorthQueryApplicationRequestQueryDenial,
    > {
        WorthQuerySessionSnapshot::query_result(self, intent)
    }

    fn query_indexed<I>(
        &self,
        intent: I,
    ) -> Result<Vec<I::Row>, WorthQueryApplicationRequestQueryDenial>
    where
        I: WorthQuerySessionQuery<S> + WorthQuerySessionIndexedQuery<S> + Clone,
    {
        WorthQuerySessionSnapshot::query_indexed(self, intent)
    }

    fn read<R>(
        &self,
        root: &<R::Root as RecordSelection>::Value,
        parameters: &R::Parameters,
    ) -> Result<Arc<R::Value>, WorthQueryReadDenial<R::Stopped>>
    where
        R: WorthQuerySessionReading<S>,
        R::Parameters: Serialize,
        R::Value: Send + Sync + 'static,
        <R::Root as RecordSelection>::Value: Clone,
    {
        WorthQuerySessionSnapshot::read::<R>(self, root, parameters)
    }
}
