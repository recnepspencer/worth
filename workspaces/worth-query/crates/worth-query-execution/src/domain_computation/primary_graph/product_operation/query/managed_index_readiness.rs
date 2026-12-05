use super::{
    WorthQueryApplicationQueryAccessContext, WorthQueryApplicationQueryAdmissionDenial,
    WorthQueryProductQueryControls, WorthQuerySelectedProductOperation,
};
use crate::facade::primary_graph::{WorthQueryManagedIndex, WorthQueryManagedIndexDenial};
use worth_query_admission::facade::authenticated_principal::WorthQueryAuthenticatedExternalPrincipal;
use worth_query_declaration::facade::{
    application_query::{
        ApplicationManagedIndexBinding, ApplicationQueryBinding, ApplicationQueryScopeBinding,
    },
    application_schema::ApplicationSchema,
};
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
use worth_query_installation::facade::WorthQueryInstalledApplicationQueryBinding;

type Access<'a, S, B> = WorthQueryApplicationQueryAccessContext<
    'a,
    S,
    <B as ApplicationQueryBinding<S>>::Principal,
    <B as ApplicationQueryBinding<S>>::PrincipalIdentity,
    <<B as ApplicationQueryBinding<S>>::ScopeBinding as ApplicationQueryScopeBinding<S>>::Scope,
>;

impl<'a, S: ApplicationSchema> WorthQuerySelectedProductOperation<'a, S> {
    pub fn ensure_managed_index_without_probe<
        B: ApplicationQueryBinding<S>,
        I: ApplicationManagedIndexBinding<S>,
    >(
        self,
        phase: &WorthQueryAdvancementPhase<'_>,
        binding: &'a WorthQueryInstalledApplicationQueryBinding<S, B>,
        external: &WorthQueryAuthenticatedExternalPrincipal<S>,
        access: &Access<'a, S, B>,
        controls: WorthQueryProductQueryControls<'a>,
    ) -> Result<
        Result<WorthQueryManagedIndex<S, I>, WorthQueryManagedIndexDenial>,
        WorthQueryApplicationQueryAdmissionDenial,
    > {
        self.inner
            .ensure_managed_index_without_probe(phase, binding, external, access, controls)
    }
}
