//! Publication entry to the selected Product principal admission owner.
use crate::facade::application_contribution::WorthQueryAdvancementPhase;
use crate::facade::primary_graph::{
    WorthQueryAuthenticatedPrincipal, WorthQueryPrincipalResolutionDenial,
    WorthQuerySelectedProductOperation,
};
use worth_query_admission::facade::authenticated_principal::{
    WorthQueryAuthenticatedExternalPrincipal, WorthQueryRequestScope,
};
use worth_query_installation::facade::{
    ApplicationIdentityScalarValueBinding, ApplicationSchema, WorthQueryInstalledPrincipalBinding,
};

pub use worth_query_execution_query::facade::domain_computation::primary_graph::product_operation::warm_principal_admission::WarmSessionAdmissionCache;

impl<Schema: ApplicationSchema> WorthQuerySelectedProductOperation<'_, Schema> {
    pub fn resolve_warm_session_principal<Binding, Mapping, Principal, Identity, IdentityBinding>(
        &self,
        _: &super::WorthQueryProgramPublicationAccess,
        phase: &WorthQueryAdvancementPhase<'_>,
        installed: &WorthQueryInstalledPrincipalBinding<
            Schema,
            Binding,
            Mapping,
            Principal,
            Identity,
            IdentityBinding,
        >,
        external: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        scope: &WorthQueryRequestScope,
        cache: &WarmSessionAdmissionCache,
    ) -> Result<
        WorthQueryAuthenticatedPrincipal<Schema, Principal, Identity>,
        WorthQueryPrincipalResolutionDenial,
    >
    where
        IdentityBinding: ApplicationIdentityScalarValueBinding<Value = Identity>,
        Identity: 'static,
    {
        self.inner()
            .resolve_warm_session_principal(phase, installed, external, scope, cache)
    }
}
