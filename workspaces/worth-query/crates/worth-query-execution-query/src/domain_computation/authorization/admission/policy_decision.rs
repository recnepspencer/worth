//! One installed ability-policy decision for one principal entity on one scope.
//!
//! This is the single evaluator behind conventional admission and fact-free
//! eligibility observation. Admission consumes an allowed decision and mints
//! its decision fact; eligibility reads the verdict and mints nothing, so the
//! two cannot disagree about who may act.

use super::validation::{denial, validate_decision_consistency};
use crate::domain_computation::authorization::bridge_authorization_binding_identity;
use crate::domain_computation::authorization::bridge_observation::lower_bridge_observation;
use crate::domain_computation::authorization::fork_ceiling::CeilingSubject;
use crate::domain_computation::authorization::installed_policy::{
    BridgeRuleBinding, WorthQueryInstalledAuthorizationPolicy,
};
use crate::domain_computation::primary_graph::{
    WorthQueryApplicationEntityIdentity, WorthQueryPrimaryGraphApplicationRuntime,
};
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal;
use worth_query_execution_lineage::facade::ResolvedReadingScope;
use worth_query_execution_runtime::facade::WorthQueryOperationAuthorizationDenial;
use worth_query_installation::facade::{
    ApplicationSchemaBindingIdentity, WorthQueryInstalledAbilityRequirement,
};
use worth_relational::facade::authorization::{
    RelationalAuthorizationObservationEvidence, RelationalAuthorizationObservationPlan,
};
use worth_relational::facade::identity::{EntityId, KindId};
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::snapshots::SnapshotHandle;
use worth_runtime_bridge::facade::BridgeAuthorizationDecisionEvidence;

/// Who is asked about, where, and against which committed snapshot.
pub struct WorthQueryInstalledPolicySubject<'a, Schema, Scope> {
    pub relational: &'a RelationalRuntime,
    pub snapshot: SnapshotHandle,
    pub principal_entity_id: EntityId,
    pub scope_identity: &'a WorthQueryApplicationEntityIdentity<Schema, Scope>,
    pub binding_identity: &'a ApplicationSchemaBindingIdentity,
}

/// A consistent, Bridge-retained decision. It is not authority: only
/// admission may turn an allowed decision into a decision fact.
pub struct WorthQueryInstalledPolicyDecision {
    relational: RelationalAuthorizationObservationEvidence,
    bridge: BridgeAuthorizationDecisionEvidence,
    /// Inside a fork, whether the fork's ceiling also holds the authority.
    within_ceiling: bool,
}

enum PolicyScope {
    Conventional(EntityId),
    Related(EntityId),
}

impl WorthQueryInstalledPolicyDecision {
    /// Whether every required path holds and no prohibiting path does, here
    /// and everywhere a fork's ceiling looks.
    pub fn is_allowed(&self) -> bool {
        self.within_ceiling && self.bridge.is_allowed()
    }

    /// An allowed verdict the fork's ceiling does not reach is a refusal.
    pub fn require_within_ceiling(
        self,
        subject: &str,
    ) -> Result<Self, WorthQueryOperationAuthorizationDenial> {
        if self.within_ceiling {
            Ok(self)
        } else {
            Err(refused(AuthorizationRefusal::ForkCeiling, subject))
        }
    }

    pub fn into_evidence(
        self,
    ) -> (
        RelationalAuthorizationObservationEvidence,
        BridgeAuthorizationDecisionEvidence,
    ) {
        (self.relational, self.bridge)
    }
}

impl<Schema, Scope> WorthQueryInstalledPolicySubject<'_, Schema, Scope>
where
    Schema: ApplicationSchema,
{
    /// Evaluates `requirement` for this subject. A refused or stopped
    /// evaluation is a denial; a completed one reports its verdict.
    pub fn decide(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        requirement: &WorthQueryInstalledAbilityRequirement,
    ) -> Result<WorthQueryInstalledPolicyDecision, WorthQueryOperationAuthorizationDenial> {
        if requirement.scope_entity() != self.scope_identity.entity_name() {
            return Err(refused(
                AuthorizationRefusal::ScopeMismatch,
                requirement.scope_entity(),
            ));
        }
        self.decide_at(
            execution,
            runtime,
            requirement,
            PolicyScope::Conventional(self.scope_identity.entity_id()),
            self.scope_identity.entity_kind(),
        )
    }

    /// An installed operation can require an ability scoped to the verified
    /// principal. The operation's independently admitted data scope still
    /// carries its exact current or applied identity.
    pub(super) fn decide_for_operation(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        requirement: &WorthQueryInstalledAbilityRequirement,
        principal_kind: KindId,
    ) -> Result<WorthQueryInstalledPolicyDecision, WorthQueryOperationAuthorizationDenial> {
        if requirement.scope_entity() == self.scope_identity.entity_name() {
            return self.decide(execution, runtime, requirement);
        }
        self.decide_at(
            execution,
            runtime,
            requirement,
            PolicyScope::Conventional(self.principal_entity_id),
            principal_kind,
        )
    }

    pub(super) fn decide_at_related(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        requirement: &WorthQueryInstalledAbilityRequirement,
        scope: &ResolvedReadingScope,
    ) -> Result<WorthQueryInstalledPolicyDecision, WorthQueryOperationAuthorizationDenial> {
        self.decide_at(
            execution,
            runtime,
            requirement,
            PolicyScope::Related(scope.entity()),
            scope.kind(),
        )
    }

    fn decide_at(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        requirement: &WorthQueryInstalledAbilityRequirement,
        scope: PolicyScope,
        scope_kind: KindId,
    ) -> Result<WorthQueryInstalledPolicyDecision, WorthQueryOperationAuthorizationDenial> {
        let installed = runtime.authorization.policy(requirement)?;
        self.validate_installation(runtime, installed, requirement, scope_kind)?;
        let judge = |snapshot: &SnapshotHandle, principal: EntityId| {
            let scope = match scope {
                PolicyScope::Conventional(entity) if entity == self.principal_entity_id => {
                    principal
                }
                PolicyScope::Conventional(entity) | PolicyScope::Related(entity) => entity,
            };
            self.evaluate(
                execution,
                runtime,
                requirement,
                (snapshot, principal, scope),
            )
        };
        let mut decision = judge(&self.snapshot, self.principal_entity_id)?;
        if !decision.is_allowed() {
            return Ok(decision);
        }
        let subject = requirement.policy();
        if let Some(ceiling) = runtime.fork_ceiling(self.relational, &self.snapshot, subject)? {
            let kind = installed.principal_kind();
            let reached = ceiling.require(execution, runtime, kind, subject, |snapshot, who| {
                let principal = match who {
                    CeilingSubject::Acting => self.principal_entity_id,
                    CeilingSubject::Forker(forker) => forker,
                };
                judge(snapshot, principal).map(|decision| decision.is_allowed())
            });
            match reached {
                Ok(()) => {}
                Err(denial) if is_ceiling_refusal(&denial) => decision.within_ceiling = false,
                Err(denial) => return Err(denial),
            }
        }
        Ok(decision)
    }

    /// The installed rule at one snapshot, for one principal on one scope.
    fn evaluate(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        requirement: &WorthQueryInstalledAbilityRequirement,
        site: (&SnapshotHandle, EntityId, EntityId),
    ) -> Result<WorthQueryInstalledPolicyDecision, WorthQueryOperationAuthorizationDenial> {
        let installed = runtime.authorization.policy(requirement)?;
        let relational = self.observe_relational(execution, installed, requirement, site)?;
        let dependency_identity = *relational.observation_identity().bytes();
        let observation = lower_bridge_observation(installed, &relational, requirement.policy())?;
        let bridge_runtime = runtime.authorization.bridge();
        let bridge = bridge_runtime.evaluate(observation).map_err(|cause| {
            WorthQueryOperationAuthorizationDenial::bridge_evaluation_rejected(
                requirement.policy(),
                cause,
            )
        })?;
        validate_decision_consistency(
            bridge_runtime,
            &relational,
            &bridge,
            dependency_identity,
            requirement.policy(),
        )?;
        Ok(WorthQueryInstalledPolicyDecision {
            relational,
            bridge,
            within_ceiling: true,
        })
    }

    fn validate_installation(
        &self,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        installed: &WorthQueryInstalledAuthorizationPolicy,
        requirement: &WorthQueryInstalledAbilityRequirement,
        scope_kind: KindId,
    ) -> Result<(), WorthQueryOperationAuthorizationDenial> {
        if installed.scope_kind() != scope_kind {
            return Err(refused(
                AuthorizationRefusal::ScopeMismatch,
                requirement.scope_entity(),
            ));
        }
        let matches = runtime.authorization.bridge().matches_installed_policy(
            installed.correspondence(),
            &bridge_authorization_binding_identity(self.binding_identity),
            requirement.ability(),
            requirement.scope_entity(),
            requirement.policy(),
            installed
                .bridge_rule_bindings()
                .iter()
                .map(BridgeRuleBinding::rule),
        );
        if matches {
            Ok(())
        } else {
            Err(refused(
                AuthorizationRefusal::PolicyNotInstalled,
                requirement.policy(),
            ))
        }
    }

    fn observe_relational(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        installed: &WorthQueryInstalledAuthorizationPolicy,
        requirement: &WorthQueryInstalledAbilityRequirement,
        (snapshot, principal, scope): (&SnapshotHandle, EntityId, EntityId),
    ) -> Result<RelationalAuthorizationObservationEvidence, WorthQueryOperationAuthorizationDenial>
    {
        let plan = RelationalAuthorizationObservationPlan::try_new(
            snapshot.clone(),
            principal,
            scope,
            installed.principal_kind(),
            installed.scope_kind(),
            installed.relational_paths().to_vec(),
        )
        .map_err(|cause| {
            WorthQueryOperationAuthorizationDenial::invalid_authorization_plan(
                requirement.policy(),
                cause,
            )
        })?;
        self.relational
            .observe_authorization(plan, execution)
            .map_err(|cause| {
                WorthQueryOperationAuthorizationDenial::relational_observation_rejected(
                    requirement.policy(),
                    cause,
                )
            })
    }
}

fn is_ceiling_refusal(denial: &WorthQueryOperationAuthorizationDenial) -> bool {
    denial.kind()
        == WorthQueryOperationAuthorizationDenialKind::Refused(AuthorizationRefusal::ForkCeiling)
}

fn refused(refusal: AuthorizationRefusal, subject: &str) -> WorthQueryOperationAuthorizationDenial {
    denial(
        WorthQueryOperationAuthorizationDenialKind::Refused(refusal),
        subject,
    )
}
