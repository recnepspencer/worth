use super::super::super::disclosure::WorthQueryApplicationQueryGovernance;
use super::super::super::WorthQueryAdmittedApplicationQueryPlan;
use super::super::super::WorthQueryApplicationQueryAccessContext;
use super::super::super::WorthQueryApplicationQueryAdmissionDenial;
use super::super::super::WorthQueryApplicationQueryAdmissionDenialKind;
use super::super::super::WorthQueryApplicationQueryControls;
use super::super::denial::denial;
use super::*;
use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
use worth_query_declaration::facade::application_query::ApplicationQueryParameterSet;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_installation::facade::WorthQueryInstalledApplicationQuery;

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
where
    Schema: ApplicationSchema,
{
    pub fn readmit_application_query_live<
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
        governance: WorthQueryApplicationQueryGovernance,
        parameters: ApplicationQueryParameterSet<Query>,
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
        let (parameters, controls) =
            self.prepare_application_query_admission(query, access, parameters, controls)?;
        if !governance.readmission_matches(
            self.authority_identity(),
            query.identity(),
            parameters.identity(),
            access.principal().principal_entity_id(),
            access.scope().entity_id(),
        ) {
            return Err(denial(
                WorthQueryApplicationQueryAdmissionDenialKind::DisclosureAuthorizationMismatch,
                query.name(),
            ));
        }
        let pending = governance.into_pending();
        self.finish_application_query_admission(
            execution, query, access, parameters, controls, pending,
        )
    }
}
