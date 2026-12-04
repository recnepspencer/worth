use super::{denial::graph_work_denial, governance_denial};
use crate::domain_computation::authorization::WorthQueryRetainedAuthorizationDecisionFacts;
use crate::domain_computation::primary_graph::{
    application_query::{
        disclosure::{
            admit_application_query_governance, FundedDisclosureContract,
            WorthQueryApplicationGovernanceBinding, WorthQueryApplicationQueryGovernance,
            WorthQueryPendingApplicationQueryGovernance,
        },
        graph_read_plan_binding::WorthQueryQueryIndexPosture,
        WorthQueryApplicationAuthorizationWorkEvidence, WorthQueryApplicationQueryAccessContext,
        WorthQueryApplicationQueryAdmissionDenial,
    },
    WorthQueryPrimaryGraphApplicationRuntime,
};
use crate::domain_computation::provider_session::WorthQueryManagedGraphWorkSession;
use worth_query_admission::facade::application_query::WorthQueryAdmittedApplicationQueryParameters;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution_attempt::facade::ports::AuthenticatedPrincipalInternalPort as _;
use worth_query_execution_layout::facade::schema_layout::WorthQueryPrimaryGraphLayout;
use worth_query_installation::facade::WorthQueryInstalledApplicationQuery;
pub struct AdmittedApplicationQueryAuthorities {
    pub authorization: WorthQueryRetainedAuthorizationDecisionFacts,
    pub authorization_work: WorthQueryApplicationAuthorizationWorkEvidence,
    pub governance: WorthQueryApplicationQueryGovernance,
    pub exact_access_snapshot: Option<worth_relational::facade::snapshots::SnapshotId>,
}

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    #[allow(clippy::too_many_arguments)]
    pub fn admit_application_query_authorities<
        Query,
        Parameters,
        QueryResult,
        Principal,
        PrincipalIdentity,
        Scope,
    >(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        graph_work: &mut WorthQueryManagedGraphWorkSession<WorthQueryPrimaryGraphLayout>,
        basis: &crate::domain_computation::primary_graph::application_query::WorthQueryApplicationQueryBasisCustody,
        security_product: &crate::basis::WorthQueryProductObservationLease,
        index_posture: &WorthQueryQueryIndexPosture,
        query: &WorthQueryInstalledApplicationQuery<Schema, Query, Parameters, QueryResult, Scope>,
        access: &WorthQueryApplicationQueryAccessContext<
            '_,
            Schema,
            Principal,
            PrincipalIdentity,
            Scope,
        >,
        parameters: &WorthQueryAdmittedApplicationQueryParameters,
        mut pending_governance: Option<WorthQueryPendingApplicationQueryGovernance>,
        disclosure: FundedDisclosureContract,
    ) -> Result<AdmittedApplicationQueryAuthorities, WorthQueryApplicationQueryAdmissionDenial>
    {
        if let Some(pending) = pending_governance.as_mut() {
            self.refresh_capability_authorization_for_graph_work(
                execution,
                pending.authorization_mut(),
                graph_work,
            )
            .map_err(WorthQueryApplicationQueryAdmissionDenial::from_authorization)?;
        }
        // Declare the reservation before the contract so that if governance
        // admission fails, `contract` drops strictly before `disclosure_memory`.
        let disclosure_memory;
        let contract;
        (contract, disclosure_memory) = disclosure.into_parts();
        let mut governance = admit_application_query_governance(
            contract,
            pending_governance,
            WorthQueryApplicationGovernanceBinding::from_session(
                graph_work,
                query.identity().clone(),
                *parameters.identity(),
                access.principal().principal_entity_id(),
                access.scope().entity_id(),
            ),
        )
        .map_err(|kind| governance_denial(kind, query.name()))?;
        governance.attach_disclosure_memory(disclosure_memory);
        let security = match index_posture {
            WorthQueryQueryIndexPosture::HistoricalAllPrimary => {
                self.admit_query_product_security_basis(execution, security_product, basis)
            }
            WorthQueryQueryIndexPosture::SelectedInstalled(prepared) => self
                .admit_query_prepared_read_security_basis(execution, security_product, basis, prepared),
        }
            .map_err(|denial| WorthQueryApplicationQueryAdmissionDenial::from_authorization(
                worth_query_execution_runtime::facade::WorthQueryOperationAuthorizationDenial::new(
                    worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind::from(denial), query.name(),
                ),
            ))?;
        let (authorization, authorization_work) =
            self.observe_application_query_access(execution, graph_work, query, access, &security)?;
        let authorization_work = authorization_work.with_capability_authorization(
            governance.authorization(),
            governance.authorization_canonical_work(),
        );
        if !authorization.belongs_to_session(graph_work.identity())
            || !governance.authorization_belongs_to_session(graph_work.identity())
        {
            return Err(graph_work_denial(query.name()));
        }
        let retained_fact_count = authorization.exact_fact_count()
            + governance
                .authorization()
                .map_or(0, |capability| capability.exact_fact_count());
        graph_work.set_retained_decision_facts(retained_fact_count);
        let exact_access_snapshot = (security.snapshot_handle() == basis.snapshot_handle())
            .then(|| security.snapshot_handle().snapshot_id());
        Ok(AdmittedApplicationQueryAuthorities {
            exact_access_snapshot,
            authorization,
            authorization_work,
            governance,
        })
    }
}
