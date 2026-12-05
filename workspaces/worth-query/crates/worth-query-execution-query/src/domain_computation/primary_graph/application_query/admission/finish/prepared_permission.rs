//! Graph continuation of the exact permission prepared before a Clean probe.

use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution_attempt::facade::ports::AuthenticatedPrincipalInternalPort as _;
use worth_query_execution_layout::facade::schema_layout::WorthQueryPrimaryGraphLayout;
use worth_query_execution_runtime::facade::ports::ProductObservationLeaseInternalPort as _;

use super::*;
use crate::domain_computation::primary_graph::application_query::admission::permission::PreparedApplicationQueryPermission;
use crate::domain_computation::primary_graph::application_query::disclosure::WorthQueryApplicationQueryGovernance;

use crate::domain_computation::provider_session::WorthQueryPreparedProductReadSessionIdentity;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    /// Consume exactly the same fresh principal, scope, selected Product and
    /// reserved session that the Clean probe used. Only a genuine disclosure
    /// need reaches this graph/index preparation.
    pub fn finish_prepared_application_query_permission<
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
        permission: PreparedApplicationQueryPermission<
            'a,
            Schema,
            Query,
            Parameters,
            QueryResult,
            Principal,
            PrincipalIdentity,
            Scope,
        >,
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
        self.finish_prepared_application_query_permission_with_native_access(execution, permission, &mut crate::domain_computation::primary_graph::application_query::ApplicationQueryNativeAccess::acquire())
    }

    pub fn finish_prepared_application_query_permission_with_native_access<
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
        permission: PreparedApplicationQueryPermission<
            'a,
            Schema,
            Query,
            Parameters,
            QueryResult,
            Principal,
            PrincipalIdentity,
            Scope,
        >,

        native: &mut crate::domain_computation::primary_graph::application_query::ApplicationQueryNativeAccess<'_>,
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
        let PreparedApplicationQueryPermission {
            issuer,
            query,
            access,
            parameters,
            controls,
            basis,
            security_product,
            session,
            disclosure,
            authorization,
            authorization_work,
            selected_access,
            shape,
        } = permission;

        if !std::ptr::eq(self, issuer) {
            return Err(denial(
                WorthQueryApplicationQueryAdmissionDenialKind::ForeignBasis,
                query.name(),
            ));
        }
        let graph = self.primary_graph().ok_or_else(|| {
            denial(
                WorthQueryApplicationQueryAdmissionDenialKind::StaleScope,
                query.name(),
            )
        })?;
        let prepared = self.prepare_application_query_graph_work_admitted(
            query,
            &parameters,
            &controls,
            shape,
            graph,
            disclosure,
        )?;
        let indexes = crate::domain_computation::primary_graph::application_query::basis::ensure_query_truth_and_security_indexes_admitted_with_native_access(execution, graph, query, access.scope().identity_index_id(), basis.selected_product().relational_basis(), security_product.relational_basis(), native)?;
        let index_posture = WorthQueryQueryIndexPosture::SelectedInstalled(indexes);
        validate_admission_request(controls.request_scope(), query.name())?;
        let graph_work = start_prepared_query_session(
            self,
            session,
            prepared.plan,
            &prepared.obligation_identity,
            query,
            &access,
            &basis,
            &security_product,
            graph,
        )?;
        if !authorization.belongs_to_session(graph_work.identity()) {
            return Err(graph_work_denial(query.name()));
        }
        let mut graph_work = graph_work;
        graph_work.set_retained_decision_facts(authorization.exact_fact_count());
        Ok(WorthQueryAdmittedApplicationQueryPlan {
            history_metadata: None,
            planned_batch_item: None,
            retain_expression_context: false,
            retain_projection_for_inspection: false,
            root_window: None,
            runtime_authority: self.authority_identity(),
            graph_authority_identity: self
                .primary_graph_authority()
                .authority_identity()
                .to_string(),
            provider_identity: self
                .primary_graph_authority()
                .provider_identity()
                .to_string(),
            query,
            principal: access.principal(),
            scope: access.scope(),
            scope_read: None,
            parameters,
            controls,
            canonical_work: prepared.canonical_work,
            continuation_index_id: prepared.continuation_index_id,
            continuation_state: None,
            basis,
            index_posture,
            security_product,
            graph_work,
            authorization,
            authorization_work,
            selected_access: Some(selected_access),
            exact_access_snapshot: None,
            governance: WorthQueryApplicationQueryGovernance::Public,
        })
    }
}

#[allow(clippy::too_many_arguments)]
fn start_prepared_query_session<
    Schema,
    Query,
    Parameters,
    QueryResult,
    Principal,
    PrincipalIdentity,
    Scope,
>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    reserved: WorthQueryPreparedProductReadSessionIdentity,
    plan: WorthQueryAdmittedGraphWorkPlan,
    obligation: &WorthQueryInstalledGraphObligationSetIdentity,
    query: &WorthQueryInstalledApplicationQuery<Schema, Query, Parameters, QueryResult, Scope>,
    access: &WorthQueryApplicationQueryAccessContext<
        '_,
        Schema,
        Principal,
        PrincipalIdentity,
        Scope,
    >,
    basis: &WorthQueryApplicationQueryBasisCustody,
    security_product: &crate::basis::WorthQueryProductObservationLease,
    graph: &WorthQueryPrimaryGraph,
) -> Result<
    WorthQueryManagedGraphWorkSession<WorthQueryPrimaryGraphLayout>,
    WorthQueryApplicationQueryAdmissionDenial,
>
where
    Schema: ApplicationSchema,
{
    WorthQueryManagedGraphWorkSession::start_query_with_reserved_identity(
        reserved,
        plan,
        application.authority_identity(),
        query.binding_identity(),
        obligation,
        query.authority_identity(),
        access.principal().principal_entity_id(),
        WorthQueryGraphWorkAccessContextAffinity::entity(access.scope().entity_id()),
        basis.identity(),
        basis.retained_product(),
        security_product,
        application.graph_work_provider_identity(),
        graph.product_read_session_port(),
    )
    .map_err(|cause| graph_work_denial(format!("{}: {cause:?}", query.name())))
}
