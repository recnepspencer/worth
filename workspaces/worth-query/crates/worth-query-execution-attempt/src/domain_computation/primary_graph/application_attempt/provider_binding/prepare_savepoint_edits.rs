//! Lower only the revised slots and new suffix of an ordinary authoring body.
use super::effect_lowering::{
    lower_provider_effect, CreatedEffectReferences, ObservedFactIndex,
    WorthQueryLoweredProviderEffect,
};
use super::{
    progression_denial, WorthQueryApplicationAttemptDenial, WorthQueryApplicationRealizedEffect,
};
use std::collections::BTreeSet;
use worth_relational::facade::{
    identity::PartitionId,
    transactions::{MutationIntent, WorkerIntentBatch},
};

pub(in super::super) fn lower(
    partition: PartitionId,
    layout: &crate::domain_computation::primary_graph::schema_layout::WorthQueryPrimaryGraphLayout,
    completed: &super::super::CompletedFactRoutes,
    effects: &[WorthQueryApplicationRealizedEffect],
    revised: &BTreeSet<usize>,
    prefix: usize,
) -> Result<(Vec<(usize, MutationIntent)>, WorkerIntentBatch), WorthQueryApplicationAttemptDenial> {
    let (facts, routes) = completed.clone().into_parts();
    let facts = ObservedFactIndex::completed(&facts, routes);
    let needs_created_refs = revised
        .iter()
        .map(|&slot| &effects[slot])
        .chain(&effects[prefix..])
        .any(|effect| {
            use worth_relational::facade::transactions::EntityReference as Entity;
            matches!(
                effect,
                WorthQueryApplicationRealizedEffect::CreateRelation {
                    from: Entity::Created(_),
                    ..
                } | WorthQueryApplicationRealizedEffect::CreateRelation {
                    to: Entity::Created(_),
                    ..
                }
            )
        });
    let created =
        CreatedEffectReferences::new(if needs_created_refs { effects } else { &[] }, partition);
    let contracts = |entity: &str, aspect: &worth_foundational::facade::AspectKey| {
        layout.aspect_binding(entity, aspect)
    };
    let lower = |effect: &WorthQueryApplicationRealizedEffect| match lower_provider_effect(
        &facts,
        &contracts,
        &created,
        partition,
        effect.clone(),
    )? {
        WorthQueryLoweredProviderEffect::Mutation { intent, .. } => Ok(intent),
        WorthQueryLoweredProviderEffect::Emission(_) => Err(progression_denial()),
    };
    let revised = revised
        .iter()
        .map(|&slot| Ok((slot, lower(&effects[slot])?)))
        .collect::<Result<Vec<_>, WorthQueryApplicationAttemptDenial>>()?;
    let mut suffix = WorkerIntentBatch::new("application-provider-attempt");
    for effect in &effects[prefix..] {
        suffix.intents.push(lower(effect)?);
    }
    Ok((revised, suffix))
}
