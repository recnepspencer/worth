//! Open on the branch selected by the currently admitted operation.
use super::*;
use crate::domain_computation::primary_graph::application_query::admission::prepare_governed_access;
use worth_query_declaration::facade::application_capability::ApplicationCapabilityRequest;

impl<'runtime, Schema>
    crate::domain_computation::primary_graph::WorthQuerySelectedProductOperation<'runtime, Schema>
where
    Schema: ApplicationSchema,
{
    #[allow(clippy::too_many_arguments)]
    pub fn open_application_query_live_whole_result<
        'principal,
        Query,
        Parameters,
        QueryResult,
        Principal,
        PrincipalIdentity,
        Scope,
    >(
        self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        query: WorthQueryInstalledApplicationQuery<Schema, Query, Parameters, QueryResult, Scope>,
        principal: &'principal WorthQueryAuthenticatedPrincipal<
            Schema,
            Principal,
            PrincipalIdentity,
        >,
        scope: WorthQueryApplicationEntityIdentity<Schema, Scope>,
        parameters: ApplicationQueryParameterSet<Query>,
        controls: WorthQueryApplicationLiveControls,
    ) -> Result<
        WorthQueryApplicationWholeResultLiveLease<
            'runtime,
            Schema,
            Query,
            Parameters,
            QueryResult,
            Principal,
            PrincipalIdentity,
            Scope,
        >,
        WorthQueryApplicationLiveOpenDenial,
    >
    where
        QueryResult: WorthQueryApplicationProjection<Schema, Query>,
    {
        let producer = self.original_settled_producer().cloned();
        let (application, product, application_basis) = self.into_parts();
        application.open_whole_result_live_with_governance(
            phase,
            WholeResultLiveOpenRequest {
                query,
                principal,
                scope,
                parameters,
                controls,
                product,
                application_basis,
                pending_governance: None,
                producer,
            },
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn open_governed_application_query_live_whole_result<
        'principal,
        Query,
        Parameters,
        QueryResult,
        Principal,
        PrincipalIdentity,
        Scope,
        Capability,
        Operation,
        Input,
    >(
        self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        query: WorthQueryInstalledApplicationQuery<Schema, Query, Parameters, QueryResult, Scope>,
        principal: &'principal WorthQueryAuthenticatedPrincipal<
            Schema,
            Principal,
            PrincipalIdentity,
        >,
        scope: WorthQueryApplicationEntityIdentity<Schema, Scope>,
        capability: crate::domain_computation::authorization::WorthQueryAdmittedApplicationCapabilityAccess<
            Schema,
            Capability,
            Operation,
            Input,
        >,
        parameters: ApplicationQueryParameterSet<Query>,
        controls: WorthQueryApplicationLiveControls,
    ) -> Result<
        WorthQueryApplicationWholeResultLiveLease<
            'runtime,
            Schema,
            Query,
            Parameters,
            QueryResult,
            Principal,
            PrincipalIdentity,
            Scope,
        >,
        WorthQueryApplicationLiveOpenDenial,
    >
    where
        QueryResult: WorthQueryApplicationProjection<Schema, Query>,
        Input: ApplicationCapabilityRequest<Schema, Capability, Scope = Scope>,
    {
        let producer = self.original_settled_producer().cloned();
        let (application, product, application_basis) = self.into_parts();
        let access = WorthQueryApplicationQueryAccessContext::new(principal, &scope);
        let pending =
            prepare_governed_access(application, &query, &access, capability, controls.request())
                .map_err(open_admission_denial)?;
        application.open_whole_result_live_with_governance(
            phase,
            WholeResultLiveOpenRequest {
                query,
                principal,
                scope,
                parameters,
                controls,
                product,
                application_basis,
                pending_governance: Some(pending),
                producer,
            },
        )
    }
}
