use crate::domain_computation::primary_graph::application_checkpoint::facts::FactSequence;
use std::collections::BTreeMap;

use worth_query_installation::facade::{
    WorthQueryCompiledApplicationOperationContracts, WorthQueryOperationFieldTouchScope,
    WorthQueryOperationTouchScope,
};

use super::effect_program::WorthQueryApplicationRealizedEffect;
use super::{
    WorthQueryApplicationEffectProgram, WorthQueryApplicationObservedFact,
    WorthQueryCompleteApplicationReadSet, WorthQueryProjectedApplicationMutation,
};
use crate::domain_computation::primary_graph::WorthQueryApplicationEntityIdentity;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind;
use worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial;

super::governance_materialization::governance_program! {
    /// Exact `Active -> Revoked` effect minted only from Query-owned transition authority.
    WorthQueryCapabilityRevocationProgram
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
    pub fn materialize_capability_revocation_program<Entity>(
        self,
        target: &WorthQueryApplicationEntityIdentity<Schema, Entity>,
    ) -> Result<
        WorthQueryCapabilityRevocationProgram<Schema, Operation, Input, Scope>,
        WorthQueryApplicationAttemptDenial,
    > {
        let binding = self
            .admission
            .capability_revocation_binding()
            .ok_or_else(|| transition_required(self.admission.operation()))?;
        validate_installed_program(
            binding.required_field_touch(),
            self.admission.allowed_graph_contract(),
        )?;
        validate_target(binding, target, &self.core.facts, &self.admission)?;
        let effect = WorthQueryApplicationRealizedEffect::UpdateEntity {
            entity: binding.target_entity().to_owned(),
            entity_id: target.entity_id(),
            fields: BTreeMap::from([(binding.status().clone(), binding.revoked().clone())]),
        };
        Ok(WorthQueryCapabilityRevocationProgram {
            program: self.materialize_governance_program(vec![effect]),
        })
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

fn transition_required(subject: impl Into<String>) -> WorthQueryApplicationAttemptDenial {
    WorthQueryApplicationAttemptDenial::new(
        WorthQueryApplicationAttemptDenialKind::CapabilityRevocationRequired,
        subject,
    )
}

fn program_mismatch(subject: impl Into<String>) -> WorthQueryApplicationAttemptDenial {
    WorthQueryApplicationAttemptDenial::new(
        WorthQueryApplicationAttemptDenialKind::CapabilityRevocationProgramMismatch,
        subject,
    )
}
