use worth_query_execution_lineage::facade::ports::PrimaryGraphInternalPort as _;
pub mod freshness_denial;
use super::super::{
    WorthQueryApplicationAuthorizationWorkEvidence, WorthQueryApplicationQueryAccessContext,
    WorthQueryApplicationQueryAdmissionDenial, WorthQueryApplicationQueryAdmissionDenialKind,
};
use super::denial::denial;
use crate::domain_computation::authorization::WorthQueryRetainedAuthorizationDecisionFacts;
use crate::domain_computation::primary_graph::{
    capture_principal_currentness_admitted, WorthQueryPrimaryGraphApplicationRuntime,
    WorthQueryPrincipalResolutionMode,
};
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_installation::facade::WorthQueryInstalledApplicationQuery;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub fn observe_application_query_access<
        Principal,
        PrincipalIdentity,
        Scope,
        Query,
        Parameters,
        QueryResult,
    >(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        graph_work: &mut crate::domain_computation::provider_session::WorthQueryManagedGraphWorkSession,
        query: &WorthQueryInstalledApplicationQuery<Schema, Query, Parameters, QueryResult, Scope>,
        access: &WorthQueryApplicationQueryAccessContext<
            '_,
            Schema,
            Principal,
            PrincipalIdentity,
            Scope,
        >,
        security: &crate::domain_computation::primary_graph::product_operation::WorthQueryProductSecurityBasis<'_>,
        source_audience: Option<&super::super::managed_index::maintained_read::AudienceSource<'_>>,
    ) -> Result<
        (
            WorthQueryRetainedAuthorizationDecisionFacts,
            WorthQueryApplicationAuthorizationWorkEvidence,
        ),
        WorthQueryApplicationQueryAdmissionDenial,
    > {
        let session_identity = graph_work.identity();
        let scope = access.scope();
        let graph = self.primary_graph().ok_or_else(|| {
            denial(
                WorthQueryApplicationQueryAdmissionDenialKind::StaleScope,
                query.name(),
            )
        })?;
        let principal = access.principal();
        let principal_currentness =
            capture_principal_currentness_admitted(self, principal, session_identity).map_err(
                |_| {
                    denial(
                        WorthQueryApplicationQueryAdmissionDenialKind::StalePrincipal,
                        principal.binding(),
                    )
                },
            )?;
        let entity_resolution = graph.retain_entity_resolution_context();
        let policy = graph
            .integration_handle()
            .with_runtime(execution, |runtime| {
                let snapshot = security.snapshot_handle();
                if !graph_work.admits_authorization_snapshot(snapshot) {
                    return Err(denial(
                        WorthQueryApplicationQueryAdmissionDenialKind::GraphWorkAdmissionUnavailable,
                        query.name(),
                    ));
                }
                if !principal.resolved_on_snapshot(snapshot)
                    && !principal_currentness.remains_current_in(execution, runtime, snapshot)
                        .map_err(|cause| map_authorization_denial(
                            crate::domain_computation::authorization::admission::validation::denial(cause, principal.binding())
                        ))?
                {
                    return Err(denial(
                        WorthQueryApplicationQueryAdmissionDenialKind::StalePrincipal,
                        principal.binding(),
                    ));
                }
                if !scope.resolved_on_snapshot(snapshot) {
                    entity_resolution
                        .at_snapshot(
                            runtime,
                            snapshot,
                            WorthQueryPrincipalResolutionMode::Ordinary,
                        )
                        .and_then(|truth| truth.validate_entity_freshness(execution, scope))
                        .map_err(|cause| {
                            denial(freshness_denial::entity(cause.kind()), query.name())
                        })?;
                }
                if let Some(audience) = source_audience {
                    if !audience.admits(query.identity(), snapshot) {
                        use worth_query_execution_contracts::facade::{
                            WorthQueryOperationAuthorizationDenialKind as Kind,
                            WorthQueryOperationAuthorizationRefusalKind as Refusal,
                        };
                        return Err(denial(
                            WorthQueryApplicationQueryAdmissionDenialKind::Authorization(
                                Kind::Refused(Refusal::StaleAuthorization),
                            ),
                            query.name(),
                        ));
                    }
                    return Ok(Vec::new());
                }
                self.observe_query_authorization(
                    execution,
                    session_identity,
                    runtime,
                    snapshot.clone(),
                    query,
                    access,
                )
                .map_err(map_authorization_denial)
            })?;
        let work = WorthQueryApplicationAuthorizationWorkEvidence::from_dependencies(&policy)
            .with_principal_sequence(principal.substrate_sequence());
        let work = work.with_admission_security_product_resolution();
        let authorization = if policy.is_empty() {
            WorthQueryRetainedAuthorizationDecisionFacts::principal(principal_currentness)
        } else {
            WorthQueryRetainedAuthorizationDecisionFacts::abilities(principal_currentness, policy)
        };
        Ok((authorization, work))
    }
}

fn map_authorization_denial(
    authorization: worth_query_execution_runtime::facade::WorthQueryOperationAuthorizationDenial,
) -> WorthQueryApplicationQueryAdmissionDenial {
    WorthQueryApplicationQueryAdmissionDenial::from_authorization(authorization)
}
