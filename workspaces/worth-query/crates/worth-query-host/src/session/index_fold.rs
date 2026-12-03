//! Folds over one maintained index, typed by the index alone.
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
use worth_query_publication::facade::application_entry::{
    WorthQueryApplicationReadObservation, WorthQueryApplicationRequestQueryDenial,
};

use super::{QueryBinding, WorthQueryHostSession};

/// The folds of index `I` on this Session's branch.
///
/// Each call names a Parent query of `I`. It supplies the scope and the read
/// authority; its probe is not matched. The Source is read afresh under the
/// Session's policy, so a fold never answers from a stale or unauthorized root.
pub struct SessionIndex<'call, 'home, Schema: ApplicationSchema, Program, I> {
    session: &'call WorthQueryHostSession<'home, Schema, Program>,
    index: std::marker::PhantomData<fn() -> I>,
}

impl<'home, Schema: ApplicationSchema, Program> WorthQueryHostSession<'home, Schema, Program> {
    /// Fold a natively maintained index that declares its `summary`.
    pub const fn index<I: WorthQueryManagedIndexFold<Schema>>(
        &self,
    ) -> SessionIndex<'_, 'home, Schema, Program, I> {
        SessionIndex {
            session: self,
            index: std::marker::PhantomData,
        }
    }
}

impl<Schema, Program, I> SessionIndex<'_, '_, Schema, Program, I>
where
    Schema: ApplicationSchema,
    I: WorthQueryManagedIndexFold<Schema>,
{
    /// The summary of every row in the Parent's scope, read from the cached root.
    pub fn root_summary<Parent>(
        &self,
        parent: Parent,
    ) -> Result<AdmittedOrderedIndexFold<I::Summary>, WorthQueryApplicationRequestQueryDenial>
    where
        Parent: ApplicationManagedIndexQueryIntent<Schema, Index = I>,
        <QueryBinding<Schema, Parent> as ApplicationQueryBinding<Schema>>::ScopeBinding:
            ApplicationQueryScopeResolution<
                Schema,
                <QueryBinding<Schema, Parent> as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
            >,
{
        let scope = self.session.fresh_scope();
        let principal = self.session.call_principal();
        let request = self.session.request_as(&principal, &scope);
        self.session
            .with_funded_advancement(&scope, |phase| {
                request.query(parent).fold_index_in_advancement::<I>(&phase)
            })
            .map_err(WorthQueryApplicationRequestQueryDenial::ExecutionRequest)?
    }

    /// The summary of the rows between two keys of the index's own order. A
    /// reversed range folds nothing. O(log N) expected.
    pub fn range_summary<Parent>(
        &self,
        parent: Parent,
        keys: impl RangeBounds<I::Key>,
    ) -> Result<AdmittedOrderedIndexFold<I::Summary>, WorthQueryApplicationRequestQueryDenial>
    where
        I: WorthQueryManagedIndexRangeFold<Schema>,
        Parent: ApplicationManagedIndexQueryIntent<Schema, Index = I>,
        <QueryBinding<Schema, Parent> as ApplicationQueryBinding<Schema>>::ScopeBinding:
            ApplicationQueryScopeResolution<
                Schema,
                <QueryBinding<Schema, Parent> as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
            >,
{
        let scope = self.session.fresh_scope();
        let principal = self.session.call_principal();
        let request = self.session.request_as(&principal, &scope);
        self.session
            .with_funded_advancement(&scope, |phase| {
                request
                    .query(parent)
                    .fold_index_range_in_advancement::<I>(&phase, keys)
            })
            .map_err(WorthQueryApplicationRequestQueryDenial::ExecutionRequest)?
    }
}

/// The folds of index `I` at a pinned [`super::WorthQuerySessionSnapshot`] basis.
///
/// Branch-head principal authorization runs fresh on every call before any root
/// lookup, while the index rows and summaries come strictly from the pinned
/// commit (`proofs/lean/managed_multikey_index/ManagedMultikeyIndex/PinnedSnapshot.lean`).
pub struct SessionSnapshotIndex<'call, 'home, Schema: ApplicationSchema, Program, I> {
    pub(super) session: &'call WorthQueryHostSession<'home, Schema, Program>,
    pub(super) observation: &'call WorthQueryApplicationReadObservation,
    pub(super) index: std::marker::PhantomData<fn() -> I>,
}

impl<Schema, Program, I> SessionSnapshotIndex<'_, '_, Schema, Program, I>
where
    Schema: ApplicationSchema,
    I: WorthQueryManagedIndexFold<Schema>,
{
    /// The summary of every row in the Parent's scope at the pinned snapshot.
    pub fn root_summary<Parent>(
        &self,
        parent: Parent,
    ) -> Result<AdmittedOrderedIndexFold<I::Summary>, WorthQueryApplicationRequestQueryDenial>
    where
        Parent: ApplicationManagedIndexQueryIntent<Schema, Index = I>,
        <QueryBinding<Schema, Parent> as ApplicationQueryBinding<Schema>>::ScopeBinding:
            ApplicationQueryScopeResolution<
                Schema,
                <QueryBinding<Schema, Parent> as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
            >,
    {
        let scope = self.session.fresh_scope();
        let principal = self.session.call_principal();
        let request = self.session.request_as(&principal, &scope);
        self.session
            .with_funded_advancement(&scope, |phase| {
                request
                    .at(self.observation)
                    .query(parent)
                    .fold_index_in_advancement::<I>(&phase)
            })
            .map_err(WorthQueryApplicationRequestQueryDenial::ExecutionRequest)?
    }

    /// The summary of the rows between two keys at the pinned snapshot.
    pub fn range_summary<Parent>(
        &self,
        parent: Parent,
        keys: impl RangeBounds<I::Key>,
    ) -> Result<AdmittedOrderedIndexFold<I::Summary>, WorthQueryApplicationRequestQueryDenial>
    where
        I: WorthQueryManagedIndexRangeFold<Schema>,
        Parent: ApplicationManagedIndexQueryIntent<Schema, Index = I>,
        <QueryBinding<Schema, Parent> as ApplicationQueryBinding<Schema>>::ScopeBinding:
            ApplicationQueryScopeResolution<
                Schema,
                <QueryBinding<Schema, Parent> as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
            >,
    {
        let scope = self.session.fresh_scope();
        let principal = self.session.call_principal();
        let request = self.session.request_as(&principal, &scope);
        self.session
            .with_funded_advancement(&scope, |phase| {
                request
                    .at(self.observation)
                    .query(parent)
                    .fold_index_range_in_advancement::<I>(&phase, keys)
            })
            .map_err(WorthQueryApplicationRequestQueryDenial::ExecutionRequest)?
    }
}
