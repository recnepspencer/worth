//! Read authored persistent-name projections on the selected Session basis.

use worth_query_declaration::facade::{
    application_program::ApplicationProgramDefinition, application_schema::ApplicationSchema,
};
use worth_query_execution::facade::primary_graph::WorthQueryApplicationProjection;
use worth_query_publication::facade::application_entry::WorthQueryApplicationRequestQueryDenial;

use super::{QueryMarker, WorthQueryHostSession, WorthQuerySessionQuery};

pub struct SessionNaming<'call, 'home, S: ApplicationSchema, P> {
    session: &'call WorthQueryHostSession<'home, S, P>,
}

#[derive(Debug)]
pub enum SessionNamingReadDenial {
    ProjectionDoesNotReadNames,
    Query(Box<WorthQueryApplicationRequestQueryDenial>),
}

worth_query_admission::query_denial_report!(
    SessionNamingReadDenial, "query.host.naming.read", "The naming read could not complete.",
    match {
        Self::ProjectionDoesNotReadNames => (InvalidInput),
        Self::Query(cause) => (from cause.as_ref()),
    }
);

impl<'home, S: ApplicationSchema, P> WorthQueryHostSession<'home, S, P> {
    pub fn naming(&self) -> SessionNaming<'_, 'home, S, P> {
        SessionNaming { session: self }
    }
}

impl<S: ApplicationSchema, P: ApplicationProgramDefinition<S>> SessionNaming<'_, '_, S, P> {
    /// Project names and other disclosed fields in the same admitted read.
    pub fn read<I>(&self, intent: I) -> Result<Vec<I::Row>, SessionNamingReadDenial>
    where
        I: WorthQuerySessionQuery<S>,
        I::Row: WorthQueryApplicationProjection<S, QueryMarker<S, I>>,
    {
        if !I::Row::PROJECTS_PERSISTENT_NAMES {
            return Err(SessionNamingReadDenial::ProjectionDoesNotReadNames);
        }
        self.session
            .query(intent)
            .map_err(|cause| SessionNamingReadDenial::Query(Box::new(cause)))
    }
}
