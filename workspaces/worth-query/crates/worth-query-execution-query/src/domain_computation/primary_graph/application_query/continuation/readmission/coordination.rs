use super::super::affinity::validate_continuation_affinity;
use super::super::affinity::WorthQueryValidatedContinuationAffinity;
use super::super::authority::WorthQueryApplicationQueryContinuation;
use super::*;
use crate::domain_computation::primary_graph::application_query::admission::prepare_governed_access;
use crate::domain_computation::primary_graph::application_query::disclosure::WorthQueryPendingApplicationQueryGovernance;
use crate::domain_computation::primary_graph::application_query::graph_read_plan_binding::WorthQueryAdmittedContinuationState;
use crate::domain_computation::primary_graph::application_query::WorthQueryAdmittedApplicationQueryPlan;
use crate::domain_computation::primary_graph::application_query::WorthQueryApplicationQueryAccessContext;
use crate::domain_computation::primary_graph::application_query::WorthQueryApplicationQueryControls;
use crate::domain_computation::primary_graph::application_query::WorthQueryApplicationQueryResumeControls;
use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
use worth_query_declaration::facade::application_capability::ApplicationCapabilityRequest;
use worth_query_declaration::facade::application_query::ApplicationQueryParameterSet;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;
use worth_query_installation::facade::WorthQueryInstalledApplicationQuery;

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
where
    Schema: ApplicationSchema,
{
    pub fn readmit_application_query_continuation<
        'a,
        Query,
        Parameters,
        QueryResult,
        Principal,
        PrincipalIdentity,
        Scope,
    >(
        &'a self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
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
        parameters: ApplicationQueryParameterSet<Query>,
        continuation: WorthQueryApplicationQueryContinuation<
            Schema,
            Query,
            Parameters,
            QueryResult,
            Scope,
        >,
        controls: WorthQueryApplicationQueryResumeControls<'a>,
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
        let request = match execution_request_for(phase, &self.product_runtime) {
            Ok(request) => request,
            Err(_) => return Err(crate::domain_computation::primary_graph::WorthQueryApplicationQueryAdmissionDenial::new(crate::domain_computation::primary_graph::WorthQueryApplicationQueryAdmissionDenialKind::Authorization(worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind::Refused(AuthorizationRefusal::ForeignPhase)), query.name())),
        };
        let execution = &request;

        let affinity =
            validate_continuation_affinity(self, query, access.scope().entity_id(), continuation)?;
        let query_controls = WorthQueryApplicationQueryControls::continuation_resume(
            affinity.product.retained_clone(),
            controls,
        );
        self.finish_continuation_readmission(
            execution,
            query,
            access,
            parameters,
            query_controls,
            affinity,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn readmit_governed_application_query_continuation<
        'a,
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
        &'a self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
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
        capability: crate::domain_computation::authorization::WorthQueryAdmittedApplicationCapabilityAccess<
            Schema,
            Capability,
            Operation,
            Input,
        >,
        parameters: ApplicationQueryParameterSet<Query>,
        continuation: WorthQueryApplicationQueryContinuation<
            Schema,
            Query,
            Parameters,
            QueryResult,
            Scope,
        >,
        controls: WorthQueryApplicationQueryResumeControls<'a>,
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
    >
    where
        Input: ApplicationCapabilityRequest<Schema, Capability, Scope = Scope>,
    {
        let request = match execution_request_for(phase, &self.product_runtime) {
            Ok(request) => request,
            Err(_) => return Err(crate::domain_computation::primary_graph::WorthQueryApplicationQueryAdmissionDenial::new(crate::domain_computation::primary_graph::WorthQueryApplicationQueryAdmissionDenialKind::Authorization(worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind::Refused(AuthorizationRefusal::ForeignPhase)), query.name())),
        };
        let execution = &request;

        let affinity =
            validate_continuation_affinity(self, query, access.scope().entity_id(), continuation)?;
        let query_controls = WorthQueryApplicationQueryControls::continuation_resume(
            affinity.product.retained_clone(),
            controls,
        );
        let pending = prepare_governed_access(
            self,
            query,
            access,
            capability,
            query_controls.request_scope(),
        )?;
        self.finish_continuation_readmission(
            execution,
            query,
            access,
            parameters,
            query_controls,
            affinity,
            Some(pending),
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn finish_continuation_readmission<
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
        parameters: ApplicationQueryParameterSet<Query>,
        query_controls: WorthQueryApplicationQueryControls<'a, Schema>,
        affinity: WorthQueryValidatedContinuationAffinity,
        pending: Option<WorthQueryPendingApplicationQueryGovernance>,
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
        let (parameters, query_controls) =
            self.prepare_application_query_admission(query, access, parameters, query_controls)?;
        if !parameters
            .canonical_basis()
            .is_equivalent_to(&affinity.parameter_basis)
        {
            return Err(denial(
                WorthQueryApplicationQueryAdmissionDenialKind::ContinuationParameterMismatch,
                query.name(),
            ));
        }
        let mut plan = self.finish_application_query_admission(
            execution,
            query,
            access,
            parameters,
            query_controls,
            pending,
        )?;
        plan.continuation_state = Some(WorthQueryAdmittedContinuationState {
            expected_generation: affinity.index_generation,
            boundary: affinity.boundary,
            page_ordinal: affinity.page_ordinal,
        });
        Ok(plan)
    }
}
