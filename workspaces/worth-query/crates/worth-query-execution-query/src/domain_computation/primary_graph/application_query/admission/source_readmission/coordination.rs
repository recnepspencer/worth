use super::super::super::WorthQueryAdmittedApplicationQueryPlan;
use super::super::super::WorthQueryApplicationQueryAccessContext;
use super::super::super::WorthQueryApplicationQueryAdmissionDenial;
use super::super::super::WorthQueryApplicationQueryAdmissionDenialKind;
use super::super::super::WorthQueryObservedSource;
use super::*;
use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_installation::facade::WorthQueryInstalledApplicationQuery;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    /// Reissue the retained source's parameters only after a fresh principal,
    /// scope, installed query, request, and basis have been selected.
    pub fn readmit_application_query_from_observed<
        'a,
        Query,
        Parameters,
        QueryResult,
        Principal,
        PrincipalIdentity,
        Scope,
    >(
        &'a self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        query: &'a WorthQueryInstalledApplicationQuery<
            Schema,
            Query,
            Parameters,
            QueryResult,
            Scope,
        >,
        access: &WorthQueryApplicationQueryAccessContext<
            'a,
            Schema,
            Principal,
            PrincipalIdentity,
            Scope,
        >,
        observed: &WorthQueryObservedSource<Query>,
        controls: WorthQueryApplicationQueryControls<'a, Schema>,
    ) -> Result<
        WorthQueryAdmittedApplicationQueryPlan<
            'a,
            Schema,
            Query,
            Parameters,
            QueryResult,
            Principal,
            PrincipalIdentity,
            Scope,
        >,
        WorthQueryApplicationQueryAdmissionDenial,
    > {
        let prepared =
            self.prepare_application_query_from_observed(query, access, observed, controls)?;
        let (parameters, controls) = prepared.into_parts();
        self.finish_application_query_readmission(
            execution, query, access, parameters, controls, None,
        )
    }

    pub fn prepare_application_query_from_observed<
        'a,
        Query,
        Parameters,
        QueryResult,
        Principal,
        PrincipalIdentity,
        Scope,
    >(
        &'a self,
        query: &'a WorthQueryInstalledApplicationQuery<
            Schema,
            Query,
            Parameters,
            QueryResult,
            Scope,
        >,
        access: &WorthQueryApplicationQueryAccessContext<
            'a,
            Schema,
            Principal,
            PrincipalIdentity,
            Scope,
        >,
        observed: &WorthQueryObservedSource<Query>,
        controls: WorthQueryApplicationQueryControls<'a, Schema>,
    ) -> Result<
        PreparedApplicationQuerySourceReadmission<'a, Schema>,
        WorthQueryApplicationQueryAdmissionDenial,
    > {
        let selector = observed.retained_scope_selector();

        if observed.runtime_authority() != self.authority_identity().as_u64()
            || observed.query_identity() != *query.identity()
            || observed.schema_binding() != *query.binding_identity()
        {
            return Err(WorthQueryApplicationQueryAdmissionDenial::new(
                WorthQueryApplicationQueryAdmissionDenialKind::InstalledQuery(
                    worth_query_installation::facade::WorthQueryApplicationQueryInstallationDenialKind::StaleGeneration,
                ),
                query.name(),
            ));
        }
        if selector.locator() != access.scope().identity_locator()
            || selector.value() != access.scope().identity_value()
        {
            return Err(WorthQueryApplicationQueryAdmissionDenial::new(
                WorthQueryApplicationQueryAdmissionDenialKind::StaleScope,
                query.name(),
            ));
        }
        let (parameters, controls) = self.prepare_application_query_source_readmission(
            query,
            access,
            &observed.parameters(),
            controls,
        )?;
        Ok(PreparedApplicationQuerySourceReadmission {
            query_identity: query.identity().clone(),
            parameters,
            controls,
        })
    }
}
