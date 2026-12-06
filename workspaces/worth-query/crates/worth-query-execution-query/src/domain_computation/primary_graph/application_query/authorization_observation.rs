use worth_execution::ExecutionRequest;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_installation::facade::{
    WorthQueryInstalledApplicationQuery, WorthQueryInstalledApplicationQueryAuthorization,
};

use super::row_audience::RowAudience;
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
            WorthQueryInstalledApplicationQueryAuthorization::Public
            | WorthQueryInstalledApplicationQueryAuthorization::RowAbility(_) => return Ok(()),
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

    pub(super) fn admit_row_audience<Q, P, R, A, I, C>(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        runtime: &worth_relational::facade::runtime::RelationalRuntime,
        security: &worth_relational::facade::snapshots::SnapshotHandle,
        plan: &WorthQueryAdmittedApplicationQueryPlan<'_, Schema, Q, P, R, A, I, C>,
    ) -> Result<Option<RowAudience>, WorthQueryOperationAuthorizationDenial> {
        let WorthQueryInstalledApplicationQueryAuthorization::RowAbility(requirement) =
            plan.query.authorization()
        else {
            return Ok(None);
        };
        let refused = |kind| WorthQueryOperationAuthorizationDenial::new(AuthorizationDenial::Refused(kind), requirement.policy());
        let principal = plan.principal.principal_entity_id();
        let truth = plan.basis.snapshot_handle();
        let truth_commit = plan.basis.relational_observation().commit_id();
        let same_basis = truth.runtime_instance_id() == security.runtime_instance_id()
            && truth.branch_id() == security.branch_id()
            && truth.version_id() == security.version_id();
        let security_commit = if same_basis {
            truth_commit
        } else {
            Some(
                runtime
                    .history()
                    .immutable_commit_receipt_for_version(security.version_id())
                    .ok_or_else(|| refused(Refusal::StaleAuthorization))?
                    .commit_id,
            )
        };
        let current = self.resolve_governed_subject_reach_at(
            execution,
            runtime,
            (security, false, security_commit),
            principal,
            requirement,
        )?;
        let truth = if same_basis {
            current.clone()
        } else if current.is_some() {
            plan.authorization
                .validate_currentness_in(execution, runtime, truth, self.authorization.bridge())
                .map_err(|kind| WorthQueryOperationAuthorizationDenial::new(kind, requirement.policy()))?;
            self.resolve_governed_subject_reach_at(
                execution,
                runtime,
                (truth, true, truth_commit),
                principal,
                requirement,
            )?
        } else {
            None
        };
        Ok(Some(RowAudience::new(current, truth, security.clone())))
    }
}
