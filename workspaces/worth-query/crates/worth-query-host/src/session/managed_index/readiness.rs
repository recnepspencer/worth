use super::{
    ApplicationManagedIndexQueryIntent, ApplicationQueryBinding, ApplicationQueryScopeResolution,
    ApplicationSchema, QueryBinding, WorthQueryApplicationRequestQueryDenial,
    WorthQueryHostSession, WorthQueryManagedIndex,
};
use worth_query_declaration::facade::application_query::ApplicationQueryScopeBinding;

type ScopeBinding<S, I> = <QueryBinding<S, I> as ApplicationQueryBinding<S>>::ScopeBinding;

impl<S: ApplicationSchema, Program> WorthQueryHostSession<'_, S, Program> {
    /// Ensures the index for Parent query type `Intent` is ready on this branch.
    /// Pass the Parent's scope key, or `None` when the declaration scopes the
    /// query to the principal's own identity. The same Parent and Source
    /// authorization governs preparation as with [Self::ensure_index_ready].
    ///
    /// A Created registration may rebuild the complete scoped Source. Call
    /// this before pinning a snapshot that will query a possibly cold index.
    pub fn ensure_managed_index_ready<Intent: ApplicationManagedIndexQueryIntent<S>>(
        &self,
        scope_key: impl Into<
            Option<<ScopeBinding<S, Intent> as ApplicationQueryScopeBinding<S>>::Value>,
        >,
    ) -> Result<WorthQueryManagedIndex<S, Intent::Index>, WorthQueryApplicationRequestQueryDenial>
    where
        ScopeBinding<S, Intent>: ApplicationQueryScopeResolution<
            S,
            <QueryBinding<S, Intent> as ApplicationQueryBinding<S>>::PrincipalIdentity,
        >,
    {
        let scope_key = scope_key.into();
        let scope = self.fresh_scope();
        let principal = self.call_principal();
        let request = self.request_as(&principal, &scope);
        self.with_funded_advancement(&scope, |phase| {
            request.ensure_managed_index_ready_in_advancement::<Intent>(&phase, scope_key)
        })
        .map_err(WorthQueryApplicationRequestQueryDenial::ExecutionRequest)?
    }
}
