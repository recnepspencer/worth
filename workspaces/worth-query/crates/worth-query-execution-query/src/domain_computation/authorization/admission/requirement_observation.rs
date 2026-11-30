//! Installed-requirement observation and exact decision-fact minting.

use super::policy_decision::{WorthQueryInstalledPolicyDecision, WorthQueryInstalledPolicySubject};
use super::validation::denial;
use super::WorthQueryConventionalAuthorizationObservation;
use crate::domain_computation::authorization::WorthQueryAuthorizationDecisionFact;
use crate::domain_computation::authorization::WorthQueryOperationAuthorizationDenial;
use crate::domain_computation::authorization::WorthQueryOperationAuthorizationDenialKind;
use crate::domain_computation::authorization::WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal;
use crate::domain_computation::primary_graph::WorthQueryApplicationQueryAccessContext;
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution_attempt::facade::ports::AuthenticatedPrincipalInternalPort as _;
use worth_query_installation::facade::WorthQueryInstalledAbilityRequirement;
use worth_relational::facade::identity::KindId;

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
where
    Schema: ApplicationSchema,
{
    pub fn observe_query_authorization_requirement<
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
        relational: &worth_relational::facade::runtime::RelationalRuntime,
        snapshot: worth_relational::facade::snapshots::SnapshotHandle,
        query: &worth_query_installation::facade::WorthQueryInstalledApplicationQuery<
            Schema,
            Query,
            Parameters,
            QueryResult,
            Scope,
        >,
        access: &WorthQueryApplicationQueryAccessContext<
            '_,
            Schema,
            Principal,
            PrincipalIdentity,
            Scope,
        >,
        requirement: &worth_query_installation::facade::WorthQueryInstalledAbilityRequirement,
    ) -> Result<Vec<WorthQueryAuthorizationDecisionFact>, WorthQueryOperationAuthorizationDenial>
    {
        self.observe_authorization_requirements(
            execution,
            WorthQueryConventionalAuthorizationObservation {
                session_identity,
                relational,
                snapshot,
                principal: access.principal(),
                scope_identity: access.scope(),
                binding_identity: query.binding_identity(),
                requirements: std::slice::from_ref(requirement),
            },
        )
    }

    pub fn observe_authorization_requirements<Principal, PrincipalIdentity, Scope>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        observation: WorthQueryConventionalAuthorizationObservation<
            '_,
            Schema,
            Principal,
            PrincipalIdentity,
            Scope,
        >,
    ) -> Result<Vec<WorthQueryAuthorizationDecisionFact>, WorthQueryOperationAuthorizationDenial>
    {
        scan_requirements(
            execution,
            self,
            &observation,
            AuthorizationMode::exact_scope(),
        )
    }

    pub(super) fn observe_operation_authorization_requirements<
        Principal,
        PrincipalIdentity,
        Scope,
    >(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        observation: WorthQueryConventionalAuthorizationObservation<
            '_,
            Schema,
            Principal,
            PrincipalIdentity,
            Scope,
        >,
        principal_kind: KindId,
    ) -> Result<Vec<WorthQueryAuthorizationDecisionFact>, WorthQueryOperationAuthorizationDenial>
    {
        scan_requirements(
            execution,
            self,
            &observation,
            AuthorizationMode(OperationScope(principal_kind)),
        )
    }
}

/// Scope selection is fixed by the admission entry point. Only operation
/// admission can supply a separately verified principal kind.
pub(in crate::domain_computation::authorization) struct AuthorizationMode<S>(S);

pub(in crate::domain_computation::authorization) struct ExactScope;

impl AuthorizationMode<ExactScope> {
    pub(in crate::domain_computation::authorization) fn exact_scope() -> Self {
        Self(ExactScope)
    }
}
struct OperationScope(KindId);

pub(in crate::domain_computation::authorization) trait AbilityScope {
    fn decide<Schema: ApplicationSchema, Scope>(
        &self,
        subject: &WorthQueryInstalledPolicySubject<'_, Schema, Scope>,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        requirement: &WorthQueryInstalledAbilityRequirement,
    ) -> Result<WorthQueryInstalledPolicyDecision, WorthQueryOperationAuthorizationDenial>;
}

impl AbilityScope for ExactScope {
    fn decide<Schema: ApplicationSchema, Scope>(
        &self,
        subject: &WorthQueryInstalledPolicySubject<'_, Schema, Scope>,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        requirement: &WorthQueryInstalledAbilityRequirement,
    ) -> Result<WorthQueryInstalledPolicyDecision, WorthQueryOperationAuthorizationDenial> {
        subject.decide(execution, runtime, requirement)
    }
}

impl AbilityScope for OperationScope {
    fn decide<Schema: ApplicationSchema, Scope>(
        &self,
        subject: &WorthQueryInstalledPolicySubject<'_, Schema, Scope>,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        requirement: &WorthQueryInstalledAbilityRequirement,
    ) -> Result<WorthQueryInstalledPolicyDecision, WorthQueryOperationAuthorizationDenial> {
        subject.decide_for_operation(execution, runtime, requirement, self.0)
    }
}

fn scan_requirements<Schema, Principal, PrincipalIdentity, Scope>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    observation: &WorthQueryConventionalAuthorizationObservation<
        '_,
        Schema,
        Principal,
        PrincipalIdentity,
        Scope,
    >,
    mode: AuthorizationMode<impl AbilityScope>,
) -> Result<Vec<WorthQueryAuthorizationDecisionFact>, WorthQueryOperationAuthorizationDenial>
where
    Schema: ApplicationSchema,
{
    let subject = WorthQueryInstalledPolicySubject {
        relational: observation.relational,
        snapshot: observation.snapshot.clone(),
        principal_entity_id: observation.principal.principal_entity_id(),
        scope_identity: observation.scope_identity,
        binding_identity: observation.binding_identity,
    };
    scan_installed_abilities(
        execution,
        runtime,
        &subject,
        observation.requirements,
        mode,
        |requirement, decision| {
            mint_decision_fact(observation.session_identity, requirement, decision)
        },
    )
}

/// Walk the selected ability roster in its installed order. Callers choose
/// the scope posture and how to consume a decision, including fact-free reports.
pub(in crate::domain_computation::authorization) fn scan_installed_abilities<'r, Schema, Scope, T>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    subject: &WorthQueryInstalledPolicySubject<'_, Schema, Scope>,
    requirements: impl IntoIterator<Item = &'r WorthQueryInstalledAbilityRequirement>,
    mode: AuthorizationMode<impl AbilityScope>,
    mut consume: impl FnMut(
        &'r WorthQueryInstalledAbilityRequirement,
        WorthQueryInstalledPolicyDecision,
    ) -> Result<T, WorthQueryOperationAuthorizationDenial>,
) -> Result<Vec<T>, WorthQueryOperationAuthorizationDenial>
where
    Schema: ApplicationSchema,
{
    requirements
        .into_iter()
        .map(|requirement| {
            let decision = mode.0.decide(subject, execution, runtime, requirement)?;
            consume(requirement, decision)
        })
        .collect()
}

fn mint_decision_fact(
    session_identity: crate::domain_computation::provider_session::WorthQueryGraphWorkSessionIdentity,
    requirement: &WorthQueryInstalledAbilityRequirement,
    decision: WorthQueryInstalledPolicyDecision,
) -> Result<WorthQueryAuthorizationDecisionFact, WorthQueryOperationAuthorizationDenial> {
    let (evidence, bridge) = decision
        .require_within_ceiling(requirement.policy())?
        .into_evidence();
    WorthQueryAuthorizationDecisionFact::from_conventional_observation(
        session_identity,
        requirement,
        evidence,
        bridge,
    )
}
