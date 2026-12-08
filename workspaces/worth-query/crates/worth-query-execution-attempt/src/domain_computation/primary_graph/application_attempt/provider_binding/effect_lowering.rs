use crate::domain_computation::primary_graph::application_checkpoint::facts::FactSequence;
use std::collections::BTreeMap;
use std::sync::Arc;

use worth_foundational::facade::{
    AspectFieldLocator, AspectValue, PortableAspectFieldSet, PortableAspectPatchOperation,
    PortableRecordAspectPatch, SecretCustodyDenial,
};
use worth_relational::facade::identity::{EntityId, RelationId};
use worth_relational::facade::transactions::{
    ApplyRelationAspectPatchIntent, AspectFieldPatch, AspectMutationMode, CreateIntent,
    CreatedEntityRef, DeleteEntityIntent, DeleteRelationIntent, EntityMutationIntent,
    EntityReference, EntitySpec, FieldAuthoringPatch, MutationIntent, PendingSecretField,
    RelationMutationIntent, RelationSpec, UpdateEntityFieldsIntent,
};

use super::{
    progression_denial, WorthQueryApplicationEmission, WorthQueryApplicationRealizedEffect,
};
use crate::domain_computation::{
    WorthQueryProvisionalEffectAction, WorthQueryProvisionalEffectStep,
};
use worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial;

pub mod aspect_removal;
pub mod entity_field_patch;
pub mod observed_fact_index;
pub(super) type AspectContracts<'a> = dyn Fn(
        &str,
        &worth_foundational::facade::AspectKey,
    ) -> Option<&'a worth_relational::facade::schema::DeclaredAspectContractBinding>
    + 'a;
pub(super) use observed_fact_index::ObservedFactIndex;

#[derive(Clone)]
pub(super) enum WorthQueryLoweredProviderEffect {
    Mutation {
        steps: Vec<WorthQueryProvisionalEffectStep>,
        intent: MutationIntent,
    },
    Emission(WorthQueryApplicationEmission),
}

struct WorthQueryCreateRelationEffect {
    kind: worth_relational::facade::identity::KindId,
    key: String,
    from: EntityReference,
    to: EntityReference,
    fields: BTreeMap<AspectFieldLocator, AspectValue>,
}

pub(super) struct CreatedEffectReferences {
    resolved: BTreeMap<EntityReference, EntityReference>,
    symbols: BTreeMap<EntityReference, Arc<str>>,
}

impl CreatedEffectReferences {
    pub fn new(
        effects: &[WorthQueryApplicationRealizedEffect],
        mutation_partition: worth_relational::facade::identity::PartitionId,
    ) -> Self {
        let mut resolved = BTreeMap::new();
        let mut symbols = BTreeMap::new();
        for effect in effects {
            let WorthQueryApplicationRealizedEffect::CreateEntity {
                kind,
                key,
                partition,
                ..
            } = effect
            else {
                continue;
            };
            let reference = |partition_id| {
                EntityReference::Created(CreatedEntityRef {
                    partition_id,
                    kind_id: *kind,
                    client_key: worth_relational::facade::symbols::ClientKey::raw(key.clone()),
                })
            };
            let authored = reference(
                partition.resolve(worth_relational::facade::identity::PartitionId::main()),
            );
            let lowered = reference(partition.resolve(mutation_partition));
            resolved.insert(authored, lowered.clone());
            symbols.insert(lowered, created_entity_symbol(*kind, key));
        }
        Self { resolved, symbols }
    }

    fn lower(
        &self,
        reference: EntityReference,
    ) -> Result<EntityReference, WorthQueryApplicationAttemptDenial> {
        match reference {
            EntityReference::Created(_) => self
                .resolved
                .get(&reference)
                .cloned()
                .ok_or_else(progression_denial),
            existing => Ok(existing),
        }
    }
}

pub(super) fn lower_provider_effect(
    facts: &ObservedFactIndex<'_, impl FactSequence + ?Sized>,
    contracts: &AspectContracts<'_>,
    created: &CreatedEffectReferences,
    mutation_partition: worth_relational::facade::identity::PartitionId,
    effect: WorthQueryApplicationRealizedEffect,
) -> Result<WorthQueryLoweredProviderEffect, WorthQueryApplicationAttemptDenial> {
    match effect {
        WorthQueryApplicationRealizedEffect::CreateEntity {
            kind,
            key,
            fields,
            secret_fields,
            partition,
        } => lower_create_entity(
            partition.resolve(mutation_partition),
            kind,
            key,
            prepare_creation_fields(fields, secret_fields.map(|fields| *fields))?,
        ),
        WorthQueryApplicationRealizedEffect::UpdateEntity {
            entity_id, fields, ..
        } => lower_update_entity(facts, entity_id, fields),
        WorthQueryApplicationRealizedEffect::PatchEntityFields {
            entity,
            entity_id,
            mode,
            fields,
        } => entity_field_patch::lower(facts, contracts, &entity, entity_id, mode, fields),
        WorthQueryApplicationRealizedEffect::RemoveAspect {
            entity,
            entity_id,
            contract,
            fields,
        } => aspect_removal::lower(facts, contracts, &entity, entity_id, contract, fields),
        WorthQueryApplicationRealizedEffect::DeleteEntity { entity_id } => {
            lower_delete_entity(facts, entity_id)
        }
        WorthQueryApplicationRealizedEffect::CreateRelation {
            kind,
            key,
            from,
            to,
            fields,
        } => lower_create_relation(
            created,
            mutation_partition,
            WorthQueryCreateRelationEffect {
                kind,
                key,
                from,
                to,
                fields,
            },
        ),
        WorthQueryApplicationRealizedEffect::WriteRelationField(write) => {
            let [field] = write.observed.locator.field_path().fields() else {
                return Err(progression_denial());
            };
            let mut identity = String::new();
            write
                .observed
                .write_locator(&mut identity)
                .map_err(|_| progression_denial())?;
            mutation(
                vec![effect_step(WorthQueryProvisionalEffectAction::Replace {
                    target_identity: identity.into(),
                })?],
                MutationIntent::Relation(RelationMutationIntent::ApplyAspectPatch(
                    ApplyRelationAspectPatchIntent {
                        relation_id: write.observed.edge.relation_id,
                        aspect_patch: PortableRecordAspectPatch::new([
                            PortableAspectPatchOperation::PatchFields {
                                basis: write.contract,
                                selected_fields: vec![field.clone()],
                                field_sets: vec![PortableAspectFieldSet::new(
                                    field.clone(),
                                    write.value,
                                )],
                                field_clears: Vec::new(),
                            },
                        ]),
                    },
                )),
            )
        }
        WorthQueryApplicationRealizedEffect::DeleteRelation { relation_id } => {
            lower_delete_relation(facts, relation_id)
        }
        WorthQueryApplicationRealizedEffect::Emit(emission) => {
            Ok(WorthQueryLoweredProviderEffect::Emission(emission))
        }
    }
}

fn prepare_creation_fields(
    fields: BTreeMap<AspectFieldLocator, AspectValue>,
    secret_fields: Option<BTreeMap<AspectFieldLocator, PendingSecretField>>,
) -> Result<AspectFieldPatch, WorthQueryApplicationAttemptDenial> {
    let fields = AspectFieldPatch::from(fields);
    let Some(secret_fields) = secret_fields else {
        return Ok(fields);
    };
    let prepared = secret_fields
        .into_iter()
        .map(|(locator, pending)| {
            use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind as Kind;
            let field = pending.prepare().map_err(|cause| {
                let kind = match cause {
                    SecretCustodyDenial::KmsUnavailable(_) => Kind::KmsUnavailable,
                    _ => Kind::InvalidEffectValue,
                };
                WorthQueryApplicationAttemptDenial::new(kind, format!("{locator:?}"))
            })?;
            Ok((locator, field))
        })
        .collect::<Result<_, WorthQueryApplicationAttemptDenial>>()?;
    Ok(fields.with_secret_fields(prepared))
}

fn lower_create_entity(
    mutation_partition: worth_relational::facade::identity::PartitionId,
    kind: worth_relational::facade::identity::KindId,
    key: String,
    fields: AspectFieldPatch,
) -> Result<WorthQueryLoweredProviderEffect, WorthQueryApplicationAttemptDenial> {
    mutation(
        vec![effect_step(WorthQueryProvisionalEffectAction::Create {
            symbolic_identity: created_entity_symbol(kind, &key),
        })?],
        MutationIntent::Create(CreateIntent::Entity(EntitySpec {
            partition_id: mutation_partition,
            kind_id: kind,
            client_key: worth_relational::facade::symbols::ClientKey::raw(key),
            fields,
        })),
    )
}

fn lower_update_entity(
    facts: &ObservedFactIndex<'_, impl FactSequence + ?Sized>,
    entity_id: EntityId,
    fields: BTreeMap<AspectFieldLocator, AspectValue>,
) -> Result<WorthQueryLoweredProviderEffect, WorthQueryApplicationAttemptDenial> {
    let mut mode = AspectMutationMode::RequirePresent;
    let steps = fields
        .keys()
        .map(|locator| {
            let fact = facts.field_fact(entity_id, locator)?;
            if matches!(
                fact,
                super::WorthQueryApplicationObservedFact::OptionalAspectAbsent { .. }
            ) {
                mode = AspectMutationMode::UpsertOptionalOrNoopClear;
            }
            effect_step(WorthQueryProvisionalEffectAction::Replace {
                target_identity: fact.locator_identity().into(),
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    mutation(
        steps,
        MutationIntent::Entity(EntityMutationIntent::UpdateFields(
            UpdateEntityFieldsIntent {
                entity_id,
                fields: FieldAuthoringPatch {
                    field_sets: AspectFieldPatch::from(fields),
                    mode,
                    ..FieldAuthoringPatch::default()
                },
            },
        )),
    )
}

fn lower_delete_entity(
    facts: &ObservedFactIndex<'_, impl FactSequence + ?Sized>,
    entity_id: EntityId,
) -> Result<WorthQueryLoweredProviderEffect, WorthQueryApplicationAttemptDenial> {
    mutation(
        vec![effect_step(WorthQueryProvisionalEffectAction::Retire {
            target_identity: facts.entity_identity(entity_id)?.into(),
        })?],
        MutationIntent::Entity(EntityMutationIntent::Delete(DeleteEntityIntent {
            entity_id,
        })),
    )
}

fn lower_create_relation(
    created: &CreatedEffectReferences,
    mutation_partition: worth_relational::facade::identity::PartitionId,
    effect: WorthQueryCreateRelationEffect,
) -> Result<WorthQueryLoweredProviderEffect, WorthQueryApplicationAttemptDenial> {
    let from = created.lower(effect.from)?;
    let to = created.lower(effect.to)?;
    let dependencies = [&from, &to]
        .into_iter()
        .filter_map(|reference| created.symbols.get(reference).cloned());
    let step = effect_step(WorthQueryProvisionalEffectAction::Create {
        symbolic_identity: format!(
            "application-create-relation:{}:{}",
            effect.kind.as_u32(),
            effect.key
        )
        .into(),
    })?
    .with_symbolic_dependencies(dependencies)
    .map_err(|_| progression_denial())?;
    mutation(
        vec![step],
        MutationIntent::Create(CreateIntent::Relation(RelationSpec {
            partition_id: if from.partition_id() == to.partition_id()
                && (matches!(&from, EntityReference::Created(_))
                    || matches!(&to, EntityReference::Created(_)))
            {
                from.partition_id()
            } else {
                mutation_partition
            },
            kind_id: effect.kind,
            client_key: worth_relational::facade::symbols::ClientKey::raw(effect.key),
            source: from,
            target: to,
            fields: AspectFieldPatch::from(effect.fields),
        })),
    )
}

fn lower_delete_relation(
    facts: &ObservedFactIndex<'_, impl FactSequence + ?Sized>,
    relation_id: RelationId,
) -> Result<WorthQueryLoweredProviderEffect, WorthQueryApplicationAttemptDenial> {
    mutation(
        vec![effect_step(WorthQueryProvisionalEffectAction::Retire {
            target_identity: facts.relation_identity(relation_id)?.into(),
        })?],
        MutationIntent::Relation(RelationMutationIntent::Delete(DeleteRelationIntent {
            relation_id,
        })),
    )
}

fn mutation(
    steps: Vec<WorthQueryProvisionalEffectStep>,
    intent: MutationIntent,
) -> Result<WorthQueryLoweredProviderEffect, WorthQueryApplicationAttemptDenial> {
    Ok(WorthQueryLoweredProviderEffect::Mutation { steps, intent })
}

fn created_entity_symbol(kind: worth_relational::facade::identity::KindId, key: &str) -> Arc<str> {
    Arc::from(format!("application-create-entity:{}:{key}", kind.as_u32()))
}

fn effect_step(
    action: WorthQueryProvisionalEffectAction,
) -> Result<WorthQueryProvisionalEffectStep, WorthQueryApplicationAttemptDenial> {
    WorthQueryProvisionalEffectStep::new("mutation", action).map_err(|_| progression_denial())
}

#[cfg(test)]
mod tests;
