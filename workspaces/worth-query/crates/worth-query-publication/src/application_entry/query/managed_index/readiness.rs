use std::num::NonZeroUsize;

use worth_query_declaration::facade::{
    application_query::{
        ApplicationManagedIndexQueryIntent, ApplicationQueryBinding, ApplicationQueryScopeBinding,
        ApplicationQueryScopeResolution, ApplicationQueryScopeResolutionMode,
    },
    application_schema::ApplicationSchema,
};
use worth_query_execution::facade::{
    application_contribution::WorthQueryAdvancementPhase,
    primary_graph::{
        WorthQueryApplicationQueryAccessContext, WorthQueryManagedIndex,
        WorthQueryPrincipalResolutionMode, WorthQueryProductQueryControls,
    },
};

use crate::application_entry::{
    WorthQueryApplicationRequest, WorthQueryApplicationRequestQueryDenial,
};

type ScopeBinding<S, I> =
    <<I as worth_query_declaration::facade::application_query::ApplicationQueryIntent<S>>::Binding as ApplicationQueryBinding<S>>::ScopeBinding;

impl<S: ApplicationSchema> WorthQueryApplicationRequest<'_, '_, '_, S> {
    /// Admits the typed Parent's scope at the current head and prepares its
    /// index using the installed query type and scope.
    pub fn ensure_managed_index_ready_in_advancement<
        Intent: ApplicationManagedIndexQueryIntent<S>,
    >(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        scope_key: Option<<ScopeBinding<S, Intent> as ApplicationQueryScopeBinding<S>>::Value>,
    ) -> Result<WorthQueryManagedIndex<S, Intent::Index>, WorthQueryApplicationRequestQueryDenial>
    where
        ScopeBinding<S, Intent>: ApplicationQueryScopeResolution<
            S,
            <Intent::Binding as ApplicationQueryBinding<S>>::PrincipalIdentity,
        >,
    {
        use WorthQueryApplicationRequestQueryDenial as Denial;
        let binding = self
            .application
            .installed_schema()
            .installed_query_binding::<Intent::Binding>()
            .map_err(Denial::BindingInstallation)?;
        let query = binding.query();
        let selected = self
            .application
            .on_branch(self.branch)
            .select(phase)
            .map_err(Denial::ProductSelection)?;
        let principal = selected
            .resolve_application_query_principal(
                phase,
                binding.principal_binding(),
                self.principal,
                self.scope,
                Some(query.identity()),
            )
            .map_err(Denial::PrincipalResolution)?;
        let value = match (ScopeBinding::<S, Intent>::RESOLUTION_MODE, scope_key) {
            (ApplicationQueryScopeResolutionMode::InputField, Some(value)) => Some(value),
            (ApplicationQueryScopeResolutionMode::PrincipalIdentity, None) => {
                ScopeBinding::<S, Intent>::request_principal_value(principal.principal_identity())
            }
            _ => None,
        }
        .ok_or(Denial::RequestMode)?;
        let scope = selected
            .resolve_entity(
                phase,
                Intent::Binding::scope_field(),
                value,
                self.scope,
                WorthQueryPrincipalResolutionMode::Ordinary,
            )
            .map_err(Denial::ScopeResolution)?;
        let access = WorthQueryApplicationQueryAccessContext::new(&principal, &scope);
        let limits = self
            .application
            .resolve_application_query_limits(binding.limits());
        let query_maximum = NonZeroUsize::new(query.read_graph().maximum_result_count())
            .unwrap_or(NonZeroUsize::MAX);
        let controls = WorthQueryProductQueryControls::new(
            limits.maximum_results().min(query_maximum),
            self.scope,
        );
        selected
            .ensure_managed_index_without_probe::<Intent::Binding, Intent::Index>(
                phase,
                &binding,
                self.principal,
                &access,
                controls,
            )
            .map_err(Denial::Admission)?
            .map_err(Denial::ManagedIndex)
    }
}
