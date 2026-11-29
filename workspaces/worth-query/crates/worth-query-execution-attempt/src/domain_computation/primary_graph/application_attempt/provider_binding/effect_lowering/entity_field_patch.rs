//! Lower granted field edits while retaining their sealed observation identities.
use super::*;
use crate::domain_computation::primary_graph::application_attempt::effect_program::WorthQueryApplicationOptionalFieldWrite;
use worth_foundational::facade::PortableAspectContractBasis;

pub(super) fn lower(
    facts: &ObservedFactIndex<'_, impl FactSequence + ?Sized>,
    contracts: &AspectContracts<'_>,
    entity: &str,
    entity_id: EntityId,
    mut mode: AspectMutationMode,
    fields: BTreeMap<AspectFieldLocator, WorthQueryApplicationOptionalFieldWrite>,
) -> Result<WorthQueryLoweredProviderEffect, WorthQueryApplicationAttemptDenial> {
    let mut field_sets = BTreeMap::new();
    let mut field_clears = Vec::new();
    let mut steps = Vec::with_capacity(fields.len());
    for (locator, write) in fields {
        let installed =
            contracts(entity, locator.aspect().aspect_key()).ok_or_else(progression_denial)?;
        if PortableAspectContractBasis::from_contract(&installed.contract) != write.contract {
            return Err(progression_denial());
        }
        let fact = facts.field_fact(entity_id, &locator)?;
        if matches!(
            fact,
            super::super::WorthQueryApplicationObservedFact::OptionalAspectAbsent { .. }
        ) {
            mode = AspectMutationMode::UpsertOptionalOrNoopClear;
        }
        let target_identity = fact.locator_identity().into();
        let action = if let Some(value) = write.value {
            field_sets.insert(locator, value);
            WorthQueryProvisionalEffectAction::Replace { target_identity }
        } else {
            field_clears.push(locator);
            WorthQueryProvisionalEffectAction::Retire { target_identity }
        };
        steps.push(effect_step(action)?);
    }
    mutation(
        steps,
        MutationIntent::Entity(EntityMutationIntent::UpdateFields(
            UpdateEntityFieldsIntent {
                entity_id,
                fields: FieldAuthoringPatch {
                    field_sets: AspectFieldPatch::from(field_sets),
                    field_clears,
                    aspect_clears: Vec::new(),
                    mode,
                },
            },
        )),
    )
}
