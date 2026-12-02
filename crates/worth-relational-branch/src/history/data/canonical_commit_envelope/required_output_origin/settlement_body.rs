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
#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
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

/// Identify the final commands that account for the authored body's source
/// writes. An index qualifies only if all of its source contributions belong
/// to the body. Check coverage before installing the attribution.
pub fn attribute(
    context: &mut worth_execution::MapKernelContext<'_, '_>,
    authored: &[MutationIntent],
    committed: &[MutationIntent],
) -> Result<Vec<u64>, super::TransactionCommitError> {
    let mut expected = BTreeSet::new();
    for intent in authored {
        charge(context, intent)?;
        command_touches(intent, |touch| {
            expected.insert(touch);
        });
    }
    let mut accounted = BTreeSet::new();
    let mut positions = Vec::new();
    for (position, intent) in committed.iter().enumerate() {
        charge(context, intent)?;
        let mut contributes = false;
        let mut foreign = false;
        command_touches(intent, |touch| {
            contributes = true;
            foreign |= !expected.contains(&touch);
        });
        if contributes && !foreign {
            command_touches(intent, |touch| {
                accounted.insert(touch);
            });
            positions.push(position as u64);
        }
    }
    if accounted != expected {
        return Err(worth_relational_contracts::internal_port::transactions::data::outcomes::transaction_commit_error::origin_denial(
            "canonical settlement commands do not account for the authored source writes",
        ));
    }
    Ok(positions)
}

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
