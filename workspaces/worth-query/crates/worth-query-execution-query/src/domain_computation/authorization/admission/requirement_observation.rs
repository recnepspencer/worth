//! Installed-requirement observation and exact decision-fact minting.

use super::policy_decision::WorthQueryInstalledPolicySubject;
use super::validation::denial;
use super::WorthQueryConventionalAuthorizationDecisionPermit;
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
        observation.validate_all(execution, self)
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
        observation
            .requirements
            .iter()
            .map(|requirement| {
                observe_requirement(
                    execution,
                    self,
                    &observation,
                    requirement,
                    Some(principal_kind),
                )
            })
            .collect()
    }
}

pub trait ConventionalAuthorizationObservationRuntimeExt<
    Schema,
    Principal,
    PrincipalIdentity,
    Scope,
>: Sized where
    Schema: ApplicationSchema,
{
    fn validate_all(
        self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    ) -> Result<Vec<WorthQueryAuthorizationDecisionFact>, WorthQueryOperationAuthorizationDenial>;
    fn observe_one(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        requirement: &worth_query_installation::facade::WorthQueryInstalledAbilityRequirement,
    ) -> Result<WorthQueryAuthorizationDecisionFact, WorthQueryOperationAuthorizationDenial>;
}

impl<Schema, Principal, PrincipalIdentity, Scope>
    ConventionalAuthorizationObservationRuntimeExt<Schema, Principal, PrincipalIdentity, Scope>
    for WorthQueryConventionalAuthorizationObservation<
        '_,
        Schema,
        Principal,
        PrincipalIdentity,
        Scope,
    >
where
    Schema: ApplicationSchema,
{
    fn validate_all(
        self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    ) -> Result<Vec<WorthQueryAuthorizationDecisionFact>, WorthQueryOperationAuthorizationDenial>
    {
        let mut admitted = Vec::with_capacity(self.requirements.len());
        for requirement in self.requirements {
            admitted.push(self.observe_one(execution, runtime, requirement)?);
        }
        Ok(admitted)
    }

    /// Admission is the installed policy decision plus the one step
    /// eligibility observation never takes: minting the decision fact.
    fn observe_one(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        requirement: &worth_query_installation::facade::WorthQueryInstalledAbilityRequirement,
    ) -> Result<WorthQueryAuthorizationDecisionFact, WorthQueryOperationAuthorizationDenial> {
        observe_requirement(execution, runtime, self, requirement, None)
    }
}

fn observe_requirement<Schema, Principal, PrincipalIdentity, Scope>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    observation: &WorthQueryConventionalAuthorizationObservation<
        '_,
        Schema,
        Principal,
        PrincipalIdentity,
        Scope,
    >,
    requirement: &WorthQueryInstalledAbilityRequirement,
    operation_principal_kind: Option<KindId>,
) -> Result<WorthQueryAuthorizationDecisionFact, WorthQueryOperationAuthorizationDenial>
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
    let decision = match operation_principal_kind {
        Some(kind) => subject.decide_for_operation(execution, runtime, requirement, kind)?,
        None => subject.decide(execution, runtime, requirement)?,
    };
    if !decision.is_allowed() {
        return Err(denial(
            WorthQueryOperationAuthorizationDenialKind::Refused(
                AuthorizationRefusal::PermissionDenied,
            ),
            requirement.policy(),
        ));
    }
    let (evidence, bridge) = decision.into_evidence();
    Ok(
        WorthQueryAuthorizationDecisionFact::from_conventional_observation(
            WorthQueryConventionalAuthorizationDecisionPermit::new(),
            observation.session_identity,
            evidence,
            bridge,
        ),
    )
}
