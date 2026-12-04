use super::super::super::super::basis::admit_application_query_basis;
use super::super::super::super::disclosure::WorthQueryPendingApplicationQueryGovernance;
use super::super::super::super::graph_read_plan_binding::WorthQueryQueryIndexPosture;
use super::super::super::super::WorthQueryAdmittedApplicationQueryPlan;
use super::super::super::super::WorthQueryApplicationQueryAccessContext;
use super::super::super::super::WorthQueryApplicationQueryAdmissionDenial;
use super::super::super::super::WorthQueryApplicationQueryControls;
use super::*;
use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
use worth_query_admission::facade::application_query::WorthQueryAdmittedApplicationQueryParameters;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_installation::facade::WorthQueryInstalledApplicationQuery;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    /// The established public Query path retains its historical index-currency owner.
    pub fn finish_application_query_admission<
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
        parameters: WorthQueryAdmittedApplicationQueryParameters,
        controls: WorthQueryApplicationQueryControls<'a, Schema>,
        pending_governance: Option<WorthQueryPendingApplicationQueryGovernance>,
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
        self.finish_application_query_admission_with_basis(
            execution,
            query,
            access,
            parameters,
            controls,
            pending_governance,
            |basis, _security| {
                admit_application_query_basis(execution, self, basis)
                    .map(|basis| (basis, WorthQueryQueryIndexPosture::HistoricalAllPrimary))
            },
        )
    }
}
