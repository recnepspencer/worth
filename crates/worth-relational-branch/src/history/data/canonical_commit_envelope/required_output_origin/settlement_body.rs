//! Attribute source-changing canonical commands to the settlement body.
use std::collections::BTreeSet;
use worth_relational_contracts::internal_port::identity::data::record_ids::{EntityId, RelationId};
use worth_relational_contracts::internal_port::transactions::data::intents::mutation_intent::{
    CreateIntent, EntityMutationIntent as Entity, MutationIntent,
    RelationMutationIntent as Relation,
};
use worth_relational_contracts::internal_port::transactions::data::primitives::{
    EntityReference, RecordRef,
};

/// A source-qualifying part of a command. Field composition with a coupled
/// writer can alter the command's payload while these loci stay fixed.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum SettlementTouch {
    Entity(EntityId),
    PriorEndpoints(RelationId),
}

pub fn command_touches(intent: &MutationIntent, mut record: impl FnMut(SettlementTouch)) {
    use SettlementTouch::{Entity as Source, PriorEndpoints};
    match intent {
        MutationIntent::Entity(Entity::UpdateFields(change)) => record(Source(change.entity_id)),
        MutationIntent::Entity(Entity::ApplyAspectPatch(change)) => {
            record(Source(change.entity_id))
        }
        MutationIntent::Entity(Entity::Replace(change)) => {
            record(Source(change.entity_id));
            record_carried(&change.replacement.client_key, &mut record);
        }
        MutationIntent::Entity(Entity::Delete(change)) => record(Source(change.entity_id)),
        MutationIntent::Relation(Relation::Delete(change)) => {
            record(PriorEndpoints(change.relation_id))
        }
        MutationIntent::Relation(Relation::UpdateEndpoints(change)) => {
            record(PriorEndpoints(change.relation_id));
            endpoint(&change.source, &mut record);
            endpoint(&change.target, &mut record);
        }
        MutationIntent::Create(CreateIntent::Entity(spec)) => {
            record_carried(&spec.client_key, &mut record)
        }
        MutationIntent::Create(CreateIntent::EntityAspects(spec)) => {
            record_carried(&spec.client_key, &mut record)
        }
        MutationIntent::Create(CreateIntent::BulkEntities(spec)) => {
            for key in &spec.client_keys {
                record_carried(key, &mut record);
            }
        }
        MutationIntent::Create(CreateIntent::Relation(spec)) => {
            endpoint(&spec.source, &mut record);
            endpoint(&spec.target, &mut record);
        }
        MutationIntent::Create(CreateIntent::RelationAspects(spec)) => {
            endpoint(&spec.source, &mut record);
            endpoint(&spec.target, &mut record);
        }
        MutationIntent::Create(CreateIntent::BulkRelations(spec)) => {
            for (source, target) in &spec.endpoints {
                endpoint(source, &mut record);
                endpoint(target, &mut record);
            }
        }
        MutationIntent::Entity(Entity::Revalidate(_))
        | MutationIntent::Relation(Relation::ApplyAspectPatch(_) | Relation::Revalidate(_))
        | MutationIntent::Materialization(_) => {}
    }
}

fn record_carried(
    key: &worth_relational_contracts::internal_port::symbols::data::client_key::ClientKey,
    record: &mut impl FnMut(SettlementTouch),
) {
    if let Some(RecordRef::Entity(entity)) = key.carried_record() {
        record(SettlementTouch::Entity(entity));
    }
}

fn endpoint(reference: &EntityReference, record: &mut impl FnMut(SettlementTouch)) {
    match reference {
        EntityReference::Existing(entity) => record(SettlementTouch::Entity(*entity)),
        EntityReference::Created(created) => record_carried(&created.client_key, record),
    }
}

/// Resolve the source roster from authored commands and exact predecessor endpoints.
pub fn sources<E>(
    intents: impl IntoIterator<Item = SettlementTouch>,
    mut prior_endpoints: impl FnMut(RelationId) -> Result<[EntityId; 2], E>,
) -> Result<BTreeSet<EntityId>, E> {
    let mut sources = BTreeSet::new();
    let mut relations = BTreeSet::new();
    for touch in intents {
        match touch {
            SettlementTouch::Entity(entity) => {
                sources.insert(entity);
            }
            SettlementTouch::PriorEndpoints(relation) => {
                relations.insert(relation);
            }
        }
    }
    for relation in relations {
        sources.extend(prior_endpoints(relation)?);
    }
    Ok(sources)
}

pub fn touches<'a>(
    context: &mut worth_execution::MapKernelContext<'_, '_>,
    intents: impl IntoIterator<Item = &'a MutationIntent>,
) -> Result<BTreeSet<SettlementTouch>, super::TransactionCommitError> {
    let mut touches = BTreeSet::new();
    for intent in intents {
        charge(context, intent)?;
        command_touches(intent, |touch| {
            touches.insert(touch);
        });
    }
    Ok(touches)
}

mod partition;
pub use partition::{authored_positions, revalidation_target};

fn charge(
    context: &mut worth_execution::MapKernelContext<'_, '_>,
    intent: &MutationIntent,
) -> Result<(), super::TransactionCommitError> {
    let visits = match intent {
        MutationIntent::Create(CreateIntent::BulkEntities(spec)) => spec.client_keys.len(),
        MutationIntent::Create(CreateIntent::BulkRelations(spec)) => spec.endpoints.len(),
        _ => 1,
    };
    context
        .checkpoint(1 + visits as u64)
        .map_err(super::origin_request)
}

pub fn command_at(intents: &[MutationIntent], position: u64) -> Option<&MutationIntent> {
    intents.get(usize::try_from(position).ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use worth_relational_contracts::internal_port::identity::data::primitives::{
        KindId, PartitionId,
    };
    use worth_relational_contracts::internal_port::symbols::data::client_key::ClientKey;
    use worth_relational_contracts::internal_port::transactions::data::intents::mutation_intent::UpdateRelationEndpointsIntent;
    use worth_relational_contracts::internal_port::transactions::data::primitives::CreatedEntityRef;

    #[test]
    fn a_retarget_itself_names_the_carried_endpoint() {
        let region = PartitionId::main();
        let relation = RelationId::new(region, 1, 1);
        let existing = EntityId::new(region, 2, 1);
        let carried = EntityId::new(region, 3, 1);
        let command =
            MutationIntent::Relation(Relation::UpdateEndpoints(UpdateRelationEndpointsIntent {
                relation_id: relation,
                kind_id: KindId(2),
                source: EntityReference::Existing(existing),
                target: EntityReference::Created(CreatedEntityRef {
                    partition_id: region,
                    kind_id: KindId(1),
                    client_key: ClientKey::carried(&RecordRef::Entity(carried)),
                }),
            }));
        let mut touched = BTreeSet::new();
        command_touches(&command, |touch| {
            touched.insert(touch);
        });
        assert_eq!(
            touched,
            BTreeSet::from([
                SettlementTouch::Entity(existing),
                SettlementTouch::Entity(carried),
                SettlementTouch::PriorEndpoints(relation),
            ])
        );
    }
}
