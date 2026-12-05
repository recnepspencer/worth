use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_installation::facade::{
    WorthQueryInstalledApplicationQuery, WorthQueryInstalledApplicationQueryAuthorization,
};

use super::{WorthQueryAdmittedApplicationQueryPlan, WorthQueryApplicationQueryAccessContext};
use crate::domain_computation::authorization::admission::policy_decision::WorthQueryInstalledPolicySubject;
use crate::domain_computation::authorization::WorthQueryAuthorizationDecisionFact;
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;
use worth_query_execution_attempt::facade::ports::AuthenticatedPrincipalInternalPort as _;
use worth_query_execution_contracts::facade::{
    WorthQueryOperationAuthorizationDenialKind as AuthorizationDenial,
    WorthQueryOperationAuthorizationRefusalKind as Refusal,
};
use worth_query_execution_runtime::facade::WorthQueryOperationAuthorizationDenial;

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
where
    Schema: ApplicationSchema,
{
    pub fn observe_query_authorization<
        Principal,
        PrincipalIdentity,
        Scope,
        Query,
        Parameters,
        QueryResult,
    >(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        session_identity: crate::domain_computation::provider_session::WorthQueryGraphWorkSessionIdentity,
        runtime: &worth_relational::facade::runtime::RelationalRuntime,
        snapshot: worth_relational::facade::snapshots::SnapshotHandle,
        query: &WorthQueryInstalledApplicationQuery<Schema, Query, Parameters, QueryResult, Scope>,
        access: &WorthQueryApplicationQueryAccessContext<
            '_,
            Schema,
            Principal,
            PrincipalIdentity,
            Scope,
        >,
    ) -> Result<Vec<WorthQueryAuthorizationDecisionFact>, WorthQueryOperationAuthorizationDenial>
    {
        let WorthQueryInstalledApplicationQueryAuthorization::Ability(requirement) =
            query.authorization()
        else {
            return Ok(Vec::new());
        };
        self.observe_query_authorization_requirement(
            execution,
            session_identity,
            runtime,
            snapshot,
            query,
            access,
            requirement,
        )
    }

    /// Recheck the installed READ on selected truth after admitting current
    /// security. Historical truth can withhold a read but grants no authority
    /// beyond the current admission.
    pub(super) fn require_read_at_selected_truth<
        Query,
        Parameters,
        QueryResult,
        Principal,
        PrincipalIdentity,
        Scope,
    >(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        relational: &worth_relational::facade::runtime::RelationalRuntime,
        plan: &WorthQueryAdmittedApplicationQueryPlan<
            '_,
            Schema,
            Query,
            Parameters,
            QueryResult,
            Principal,
            PrincipalIdentity,
            Scope,
        >,
    ) -> Result<(), WorthQueryOperationAuthorizationDenial> {
        let requirement = match plan.query.authorization() {
            WorthQueryInstalledApplicationQueryAuthorization::Public => return Ok(()),
            WorthQueryInstalledApplicationQueryAuthorization::Ability(requirement) => requirement,
        };
        let subject = WorthQueryInstalledPolicySubject {
            relational,
            snapshot: plan.basis.snapshot_handle().clone(),
            principal_entity_id: plan.principal.principal_entity_id(),
            scope_identity: plan.scope,
            binding_identity: plan.query.binding_identity(),
        };
        let policy = requirement.policy();
        let decision = subject
            .decide(execution, self, requirement)?
            .require_within_ceiling(policy)?;
        if !decision.is_allowed() {
            return Err(WorthQueryOperationAuthorizationDenial::new(
                AuthorizationDenial::Refused(Refusal::PermissionDenied),
                policy,
            ));
        }
        Ok(())
    }
}
