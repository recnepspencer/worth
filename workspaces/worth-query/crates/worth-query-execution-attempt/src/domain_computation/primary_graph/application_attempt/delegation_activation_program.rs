use super::effect_program::WorthQueryApplicationRealizedEffect;
use super::effect_validation::denial;
use super::elevation_lifecycle_effects::effects_are_exact;
use super::{
    WorthQueryApplicationEffectProgram, WorthQueryCompleteApplicationReadSet,
    WorthQueryProjectedApplicationMutation,
};
use crate::domain_computation::authorization::delegation_progression::binding::program::WorthQueryDelegationActivationEffect;
use crate::domain_computation::authorization::WorthQueryDelegationActivationBinding;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind;
use worth_query_execution_runtime::facade::ports::AdvancementPhaseInternalPort as _;
use worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial;

super::governance_materialization::governance_program! {
    /// Exact child activation produced from Query-owned delegation authority.
    WorthQueryDelegationActivationProgram
}

impl<Schema, Operation, Input, Scope>
    WorthQueryCompleteApplicationReadSet<
        Schema,
        Operation,
        Input,
        Scope,
        WorthQueryProjectedApplicationMutation,
    >
{
    pub fn materialize_capability_delegation_program(
        self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        _allocation_policy: worth_execution::ExecutionAllocationPolicy<'_, '_>,
    ) -> Result<
        WorthQueryDelegationActivationProgram<Schema, Operation, Input, Scope>,
        WorthQueryApplicationAttemptDenial,
    > {
        phase
            .request_for_source(self.lease.handle().relational_runtime_instance_id())
            .map_err(|_| {
                denial(
                    WorthQueryApplicationAttemptDenialKind::ForeignPhase,
                    "delegation-activation-phase",
                )
            })?;
        let binding = self
            .admission
            .delegation_activation_binding()
            .ok_or_else(|| transition_required(self.admission.operation()))?;
        let effects = activation_effects(binding, self.admission.allowed_graph_contract())?;
        let program = self.materialize_governance_program(effects);
        validate_delegation_activation_program(&program)?;
        Ok(WorthQueryDelegationActivationProgram { program })
    }
}

pub fn validate_delegation_activation_program<Schema, Operation, Input, Scope>(
    program: &WorthQueryApplicationEffectProgram<Schema, Operation, Input, Scope>,
) -> Result<(), WorthQueryApplicationAttemptDenial> {
    let binding = program
        .read_set
        .admission
        .delegation_activation_binding()
        .ok_or_else(|| transition_required(program.read_set.admission.operation()))?;
    let expected =
        activation_effects(binding, program.read_set.admission.allowed_graph_contract())?;
    if effects_are_exact(&program.core.effects, &expected) {
        Ok(())
    } else {
        Err(program_mismatch(program.read_set.admission.operation()))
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

fn transition_required(subject: impl Into<String>) -> WorthQueryApplicationAttemptDenial {
    denial(
        WorthQueryApplicationAttemptDenialKind::DelegationActivationRequired,
        subject,
    )
}

fn program_mismatch(subject: impl Into<String>) -> WorthQueryApplicationAttemptDenial {
    denial(
        WorthQueryApplicationAttemptDenialKind::DelegationActivationProgramMismatch,
        subject,
    )
}
