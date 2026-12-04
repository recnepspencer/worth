//! Thin forwarding shims for `resolution` methods onto `worth-query-execution-query`.

#[allow(unused_imports, dead_code)]
mod domain_computation_primary_graph_resolution_selected_product {
    use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
    use crate::domain_computation::primary_graph::product_operation::context::WorthQuerySelectedProductOperation;
    use worth_query_admission::facade::authenticated_principal::WorthQueryAuthenticatedExternalPrincipal;
    use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
    use worth_query_execution_contracts::facade::WorthQueryPrincipalResolutionDenial;
    use worth_query_execution_lineage::facade::primary_graph::resolution::WorthQueryPrincipalResolutionMode;
    use worth_query_execution_query::facade::domain_computation::primary_graph::WorthQueryAuthenticatedPrincipal;
    use worth_query_installation::facade::ApplicationIdentityScalarValueBinding;
    use worth_query_installation::facade::ApplicationSchema;
    use worth_query_installation::facade::WorthQueryInstalledPrincipalBinding;
    impl<Schema> WorthQuerySelectedProductOperation<'_, Schema>
    where
        Schema: ApplicationSchema,
    {
        pub fn resolve_authenticated_principal<
            Binding,
            Mapping,
            Principal,
            PrincipalIdentity,
            PrincipalIdentityBinding,
        >(
            &self,
            phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
            installed_binding: &WorthQueryInstalledPrincipalBinding<
                Schema,
                Binding,
                Mapping,
                Principal,
                PrincipalIdentity,
                PrincipalIdentityBinding,
            >,
            external: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
            scope: &WorthQueryRequestScope,
            mode: WorthQueryPrincipalResolutionMode,
        ) -> Result<
            WorthQueryAuthenticatedPrincipal<Schema, Principal, PrincipalIdentity>,
            WorthQueryPrincipalResolutionDenial,
        >
        where
            PrincipalIdentityBinding:
                ApplicationIdentityScalarValueBinding<Value = PrincipalIdentity>,
            PrincipalIdentity: 'static,
        {
            self.inner.resolve_authenticated_principal::<Binding, Mapping, Principal, PrincipalIdentity, PrincipalIdentityBinding>(phase, installed_binding, external, scope, mode)
        }
        #[doc(hidden)]
        pub fn resolve_application_query_principal<
            Binding,
            Mapping,
            Principal,
            PrincipalIdentity,
            PrincipalIdentityBinding,
        >(
            &self,
            phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
            installed_binding: &WorthQueryInstalledPrincipalBinding<
                Schema,
                Binding,
                Mapping,
                Principal,
                PrincipalIdentity,
                PrincipalIdentityBinding,
            >,
            external: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
            scope: &WorthQueryRequestScope,
            query: Option<
                &worth_query_installation::facade::WorthQueryInstalledApplicationQueryIdentity,
            >,
        ) -> Result<
            WorthQueryAuthenticatedPrincipal<Schema, Principal, PrincipalIdentity>,
            WorthQueryPrincipalResolutionDenial,
        >
        where
            PrincipalIdentityBinding:
                ApplicationIdentityScalarValueBinding<Value = PrincipalIdentity>,
            PrincipalIdentity: 'static,
        {
            self.inner.resolve_authenticated_principal_in_phase::<Binding, Mapping, Principal, PrincipalIdentity, PrincipalIdentityBinding>(phase, installed_binding, external, scope, WorthQueryPrincipalResolutionMode::Ordinary, query)
        }
        pub fn validate_authenticated_principal<Principal, PrincipalIdentity>(
            &self,
            phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
            principal: &WorthQueryAuthenticatedPrincipal<Schema, Principal, PrincipalIdentity>,
            scope: &WorthQueryRequestScope,
        ) -> Result<(), WorthQueryPrincipalResolutionDenial> {
            self.inner
                .validate_authenticated_principal::<Principal, PrincipalIdentity>(
                    phase, principal, scope,
                )
        }
    }
}
