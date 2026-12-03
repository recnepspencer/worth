//! Cached transaction reads carry their exact authored prefix.
use super::relation_value::RelationalTransactionRelationValue;
use super::staged_mutations::RelationalTransactionStagedMutations;
use crate::contracts::identity::data::record_ids::{EntityId, RelationId};
use crate::contracts::storage::data::read_records::EntityReadRecord;
use crate::contracts::transactions::data::intents::mutation_intent::{
    EntityMutationIntent, RelationMutationIntent,
};

type EntityProjection = RecordProjection<EntityMutationIntent, EntityReadRecord>;
type RelationProjection =
    RecordProjection<RelationMutationIntent, RelationalTransactionRelationValue>;

/// A map is created by its first cached read: an empty `im::OrdMap` already
/// allocates a full root node, so a transaction that never reads through its
/// overlay allocates none.
#[derive(Debug, Clone, Default)]
pub struct EffectiveRecords {
    entities: Option<im::OrdMap<EntityId, EntityProjection>>,
    relations: Option<im::OrdMap<RelationId, RelationProjection>>,
}

impl EffectiveRecords {
    pub fn entity(&self, id: &EntityId) -> Option<&EntityProjection> {
        self.entities.as_ref()?.get(id)
    }

    pub fn relation(&self, id: &RelationId) -> Option<&RelationProjection> {
        self.relations.as_ref()?.get(id)
    }

    pub fn insert_entity(&mut self, id: EntityId, projection: EntityProjection) {
        self.entities
            .get_or_insert_with(im::OrdMap::new)
            .insert(id, projection);
    }

    pub fn insert_relation(&mut self, id: RelationId, projection: RelationProjection) {
        self.relations
            .get_or_insert_with(im::OrdMap::new)
            .insert(id, projection);
    }
}

#[derive(Debug, Clone)]
pub struct RecordProjection<Intent: Clone, Value> {
    pub effective: Option<Value>,
    pub staged: RelationalTransactionStagedMutations<Intent>,
    pub through_batches: usize,
    pub deleted: bool,
}
