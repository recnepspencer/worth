use super::effect_program::WorthQueryApplicationRealizedEffect;
use super::effect_validation::denial;
use crate::domain_computation::authorization::delegation_progression::binding::program::WorthQueryDelegationActivationEffect;
use crate::domain_computation::authorization::WorthQueryDelegationActivationBinding;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind;
use worth_query_execution_runtime::facade::request_execution::phase_custody::request_for_source;

use worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial;

use super::governance_materialization::{GovernanceEffects, GovernanceReadSet};
use super::provider_execution::elevation_currentness::WorthQueryElevationCommitCurrentness;
use super::WorthQueryApplicationCommitOutcome;
use crate::domain_computation::authorization::WorthQueryAdmittedApplicationOperation;

super::governance_kind_declaration::governance_kind! {
    /// Selects the capability delegation lifecycle contract.
    ///
    /// The sealed program takes the binding at materialization. Live authority
    /// and basis comparison govern commit. Direct denial carries no predecessor.
    DelegationActivation => WorthQueryDelegationActivationProgram,
    binding: WorthQueryDelegationActivationBinding => take_delegation_activation_binding,
    target: Unit,
    required: DelegationActivationRequired,
    mismatch: DelegationActivationProgramMismatch,
    direct_denial: DirectOnly,
    currentness: None,
    effects: expected_effects,
    outcome: WorthQueryApplicationCommitOutcome,
}

fn expected_effects<'binding, S, O, I, E>(
    binding: &'binding WorthQueryDelegationActivationBinding,
    read_set: &GovernanceReadSet<S, O, I, E>,
    _target: (),
) -> Result<GovernanceEffects<'binding>, WorthQueryApplicationAttemptDenial> {
    let contracts = read_set.admission.allowed_graph_contract();

    let effects = activation_effects(binding, contracts)?;
    let count = effects.len();
    Ok(GovernanceEffects::new(effects, count, None))
}

impl<Schema, Operation, Input, Scope> GovernanceReadSet<Schema, Operation, Input, Scope> {
    pub fn materialize_capability_delegation_program(
        self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        _allocation_policy: worth_execution::ExecutionAllocationPolicy<'_, '_>,
    ) -> Result<
        WorthQueryDelegationActivationProgram<Schema, Operation, Input, Scope>,
        WorthQueryApplicationAttemptDenial,
    > {
        request_for_source(phase, self.lease.handle().relational_runtime_instance_id()).map_err(
            |_| {
                denial(
                    WorthQueryApplicationAttemptDenialKind::ForeignPhase,
                    "delegation-activation-phase",
                )
            },
        )?;
        self.materialize_governance::<DelegationActivation, ()>(())
    }
}

fn activation_effects(
    binding: &WorthQueryDelegationActivationBinding,
    installed: &worth_query_installation::facade::WorthQueryCompiledApplicationOperationContracts,
) -> Result<Vec<WorthQueryApplicationRealizedEffect>, WorthQueryApplicationAttemptDenial> {
    binding
        .materialize_program(installed)
        .map_err(|()| program_mismatch("delegation activation operation contract"))
        .map(|effects| effects.into_iter().map(lower_effect).collect())
}

fn lower_effect(
    effect: WorthQueryDelegationActivationEffect,
) -> WorthQueryApplicationRealizedEffect {
    match effect {
        WorthQueryDelegationActivationEffect::CreateEntity { kind, key, fields } => {
            WorthQueryApplicationRealizedEffect::CreateEntity {
                kind,
                key,
                fields,
                secret_fields: None,
                partition: super::effect_program::WorthQueryApplicationCreationPartition::Issued,
            }
        }
        WorthQueryDelegationActivationEffect::CreateRelation {
            kind,
            key,
            from,
            to,
        } => WorthQueryApplicationRealizedEffect::CreateRelation {
            fields: Default::default(),
            kind,
            key,
            from,
            to,
        },
    }
}

fn program_mismatch(subject: impl Into<String>) -> WorthQueryApplicationAttemptDenial {
    denial(
        WorthQueryApplicationAttemptDenialKind::DelegationActivationProgramMismatch,
        subject,
    )
}
