//! Read authored persistent-name projections on the selected Session basis.

use worth_query_declaration::facade::{
    application_program::ApplicationProgramDefinition, application_schema::ApplicationSchema,
};
use worth_query_execution::facade::primary_graph::ProjectsPersistentNames;
use worth_query_publication::facade::application_entry::WorthQueryApplicationRequestQueryDenial;

use super::{WorthQueryHostSession, WorthQuerySessionQuery};

pub struct SessionNaming<'call, 'home, S: ApplicationSchema, P> {
    session: &'call WorthQueryHostSession<'home, S, P>,
}

#[derive(Debug)]
pub enum SessionNamingReadDenial {
    Query(Box<WorthQueryApplicationRequestQueryDenial>),
}

worth_query_admission::query_denial_report!(
    SessionNamingReadDenial, "query.host.naming.read", "The naming read could not complete.",
    match {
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
    ///
    /// ```compile_fail,E0277
    /// use worth_query_decl::facade::{application_program::ApplicationProgramDefinition,
    ///     application_query::ApplicationQueryBinding, application_schema::ApplicationSchema};
    /// use worth_query_host::facade::{primary_graph::WorthQueryApplicationProjection,
    ///     SessionNaming, WorthQuerySessionQuery};
    /// fn read_plain<S, P, I>(naming: &SessionNaming<'_, '_, S, P>, intent: I)
    /// where
    ///     S: ApplicationSchema,
    ///     P: ApplicationProgramDefinition<S>,
    ///     I: WorthQuerySessionQuery<S>,
    ///     I::Row: WorthQueryApplicationProjection<S, <I::Binding as ApplicationQueryBinding<S>>::Query>,
    /// {
    ///     let _ = naming.read(intent);
    /// }
    /// ```
    pub fn read<I>(&self, intent: I) -> Result<Vec<I::Row>, SessionNamingReadDenial>
    where
        I: WorthQuerySessionQuery<S>,
        I::Row: ProjectsPersistentNames,
    {
        self.session
            .query(intent)
            .map_err(|cause| SessionNamingReadDenial::Query(Box::new(cause)))
    }
}
