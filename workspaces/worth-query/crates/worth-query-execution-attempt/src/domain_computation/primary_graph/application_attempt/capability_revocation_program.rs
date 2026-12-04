use crate::domain_computation::primary_graph::application_attempt::fact::payload::FactSequence;
use std::collections::BTreeMap;

use worth_query_installation::facade::{
    WorthQueryCompiledApplicationOperationContracts, WorthQueryOperationFieldTouchScope,
    WorthQueryOperationTouchScope,
};

use super::effect_program::WorthQueryApplicationRealizedEffect;
use super::WorthQueryApplicationObservedFact;
use crate::domain_computation::primary_graph::WorthQueryApplicationEntityIdentity;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial;

use super::governance_materialization::{GovernanceEffects, GovernanceReadSet};
use super::provider_execution::elevation_currentness::WorthQueryElevationCommitCurrentness;
use super::WorthQueryApplicationCommitOutcome;
use crate::domain_computation::authorization::{
    WorthQueryAdmittedApplicationOperation, WorthQueryCapabilityRevocationBinding,
};

super::governance_kind_declaration::governance_kind! {
    /// Selects the capability revocation lifecycle contract.
    ///
    /// The sealed program takes the binding at materialization. Live authority
    /// and basis comparison govern commit. Direct denial carries no predecessor.
    CapabilityRevocation => WorthQueryCapabilityRevocationProgram,
    binding: WorthQueryCapabilityRevocationBinding => take_capability_revocation_binding,
    target: Entity,
    required: CapabilityRevocationRequired,
    mismatch: CapabilityRevocationProgramMismatch,
    direct_denial: DirectOnly,
    currentness: None,
    effects: expected_effects,
    outcome: WorthQueryApplicationCommitOutcome,
}

fn expected_effects<'binding, 'a, S: 'a, O, I, E, Entity: 'a>(
    binding: &'binding WorthQueryCapabilityRevocationBinding,
    read_set: &GovernanceReadSet<S, O, I, E>,
    target: &'a WorthQueryApplicationEntityIdentity<S, Entity>,
) -> Result<GovernanceEffects<'binding>, WorthQueryApplicationAttemptDenial> {
    let contracts = read_set.admission.allowed_graph_contract();
    validate_installed_program(binding.required_field_touch(), contracts)?;
    validate_target(binding, target, &read_set.core.facts, &read_set.admission)?;
    let effect = WorthQueryApplicationRealizedEffect::UpdateEntity {
        entity: binding.target_entity().to_owned(),
        entity_id: target.entity_id(),
        fields: BTreeMap::from([(binding.status().clone(), binding.revoked().clone())]),
    };
    let effects = vec![effect];
    Ok(GovernanceEffects::new(effects, 1, None))
}

impl<Schema, Operation, Input, Scope> GovernanceReadSet<Schema, Operation, Input, Scope> {
    pub fn materialize_capability_revocation_program<Entity>(
        self,
        target: &WorthQueryApplicationEntityIdentity<Schema, Entity>,
    ) -> Result<
        WorthQueryCapabilityRevocationProgram<Schema, Operation, Input, Scope>,
        WorthQueryApplicationAttemptDenial,
    > {
        self.materialize_governance::<CapabilityRevocation, Entity>(target)
    }
}

fn validate_installed_program(
    required: &WorthQueryOperationFieldTouchScope,
    installed: &WorthQueryCompiledApplicationOperationContracts,
) -> Result<(), WorthQueryApplicationAttemptDenial> {
    if !installed.external_effect().is_declared()
        && installed.touches().scopes().len() == 1
        && matches!(
            installed.touches().scopes().first(),
            Some(WorthQueryOperationTouchScope::WriteField(actual)) if actual == required
        )
    {
        Ok(())
    } else {
        Err(program_mismatch("capability revocation operation contract"))
    }
}

fn validate_target<Schema, Entity, Operation, Input, Scope>(
    binding: &crate::domain_computation::authorization::WorthQueryCapabilityRevocationBinding,
    target: &WorthQueryApplicationEntityIdentity<Schema, Entity>,
    facts: &(impl FactSequence + ?Sized),
    admission: &crate::domain_computation::authorization::WorthQueryAdmittedApplicationOperation<
        Schema,
        Operation,
        Input,
        Scope,
    >,
) -> Result<(), WorthQueryApplicationAttemptDenial> {
    let exact_identity = target.runtime_authority() == admission.runtime_authority()
        && target.binding_identity() == admission.binding_identity()
        && target.entity_kind() == binding.target_kind()
        && target.entity_name() == binding.target_entity()
        && target.identity_locator() == binding.identity()
        && target.identity_value() == binding.identity_value();
    let active = facts.iter().any(|fact| {
        matches!(
            fact,
            WorthQueryApplicationObservedFact::Field {
                entity_id,
                locator,
                value,
                ..
            } if *entity_id == target.entity_id()
                && locator == binding.status()
                && value == binding.active()
        )
    });
    let resource = facts.iter().any(|fact| {
        matches!(
            fact,
            WorthQueryApplicationObservedFact::Relation {
                relation_kind,
                from,
                to,
                matching_relations,
                ..
            } if *relation_kind == binding.resource_relation()
                && *from == target.entity_id()
                && *to == binding.resource()
                && matching_relations.len() == 1
        )
    });
    if exact_identity && active && resource {
        Ok(())
    } else {
        Err(program_mismatch("capability revocation target"))
    }
}

fn program_mismatch(subject: impl Into<String>) -> WorthQueryApplicationAttemptDenial {
    WorthQueryApplicationAttemptDenial::new(
        WorthQueryApplicationAttemptDenialKind::CapabilityRevocationProgramMismatch,
        subject,
    )
}
