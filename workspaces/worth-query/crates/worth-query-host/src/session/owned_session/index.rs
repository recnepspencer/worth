//! Owned-session access to admitted index folds.
use std::ops::RangeBounds;

use worth_query_declaration::facade::{
    application_query::{
        ApplicationManagedIndexQueryIntent, ApplicationQueryBinding,
        ApplicationQueryScopeResolution,
    },
    application_schema::ApplicationSchema,
};
use worth_query_execution::facade::ordered_index::{
    AdmittedOrderedIndexFold, WorthQueryManagedIndexFold, WorthQueryManagedIndexRangeFold,
};
use worth_query_publication::facade::application_entry::WorthQueryApplicationRequestQueryDenial;

use super::{WorthQueryOwnedSession, WorthQueryOwnedSessionDenial};
use crate::session::QueryBinding;
use worth_query_declaration::facade::application_program::ApplicationProgramDefinition;

/// Admitted folds of index `I` on the owned session's serving branch.
pub struct OwnedSessionIndex<'call, Schema: ApplicationSchema, Program, I> {
    session: &'call WorthQueryOwnedSession<Schema, Program>,
    index: std::marker::PhantomData<fn() -> I>,
}

impl<S, P> WorthQueryOwnedSession<S, P>
where
    S: ApplicationSchema + 'static,
    P: ApplicationProgramDefinition<S> + 'static,
{
    /// Fold a natively maintained index that declares its summary.
    pub const fn index<I: WorthQueryManagedIndexFold<S>>(&self) -> OwnedSessionIndex<'_, S, P, I> {
        OwnedSessionIndex {
            session: self,
            index: std::marker::PhantomData,
        }
    }
}

impl<Schema, Program, I> OwnedSessionIndex<'_, Schema, Program, I>
where
    Schema: ApplicationSchema + 'static,
    Program: ApplicationProgramDefinition<Schema> + 'static,
    I: WorthQueryManagedIndexFold<Schema>,
{
    /// The summary of every row in the Parent's scope, read from the cached root.
    pub fn root_summary<Parent>(
        &self,
        parent: Parent,
    ) -> Result<AdmittedOrderedIndexFold<I::Summary>, WorthQueryOwnedSessionDenial<WorthQueryApplicationRequestQueryDenial>>
    where
        Parent: ApplicationManagedIndexQueryIntent<Schema, Index = I>,
        <QueryBinding<Schema, Parent> as ApplicationQueryBinding<Schema>>::ScopeBinding:
            ApplicationQueryScopeResolution<
                Schema,
                <QueryBinding<Schema, Parent> as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
            >,
{
        self.session
            .try_with_session(|session| session.index::<I>().root_summary(parent))
    }

    /// The summary of the rows between two keys of the index's own order. A
    /// reversed range folds nothing. O(log N) expected.
    pub fn range_summary<Parent>(
        &self,
        parent: Parent,
        keys: impl RangeBounds<I::Key>,
    ) -> Result<AdmittedOrderedIndexFold<I::Summary>, WorthQueryOwnedSessionDenial<WorthQueryApplicationRequestQueryDenial>>
    where
        I: WorthQueryManagedIndexRangeFold<Schema>,
        Parent: ApplicationManagedIndexQueryIntent<Schema, Index = I>,
        <QueryBinding<Schema, Parent> as ApplicationQueryBinding<Schema>>::ScopeBinding:
            ApplicationQueryScopeResolution<
                Schema,
                <QueryBinding<Schema, Parent> as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
            >,
{
        self.session
            .try_with_session(|session| session.index::<I>().range_summary(parent, keys))
    }
}
