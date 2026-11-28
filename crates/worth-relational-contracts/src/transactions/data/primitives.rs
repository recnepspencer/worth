use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::identity::data::{EntityId, KindId, PartitionId, RelationId};
use crate::symbols::data::ClientKey;

use super::intents::MutationIntent;
use crate::transactions::data::aspect_field_patch::AspectFieldPatch;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct TransactionId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct SavepointId(pub u64);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkerIntentBatch {
    pub name: String,
    pub partition_key: Option<String>,
    pub worker_local_only: bool,
    pub intents: Vec<MutationIntent>,
}

impl WorkerIntentBatch {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            partition_key: None,
            worker_local_only: true,
            intents: Vec::new(),
        }
    }

    /// Conservative retained size, including spare capacity and the backing
    /// of every intent. The vector already contains the inline intent sizes.
    pub fn estimated_retained_bytes(&self) -> usize {
        let header = std::mem::size_of::<Self>()
            .saturating_add(self.name.capacity())
            .saturating_add(self.partition_key.as_ref().map_or(0, String::capacity))
            .saturating_add(self.intents.capacity() * std::mem::size_of::<MutationIntent>());
        self.intents.iter().fold(header, |bytes, intent| {
            bytes.saturating_add(intent.retained_backing_bytes())
        })
    }

    pub fn with_partition_key(mut self, partition_key: impl Into<String>) -> Self {
        self.partition_key = Some(partition_key.into());
        self
    }

    pub fn push(mut self, intent: MutationIntent) -> Self {
        self.intents.push(intent);
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
/// A typed physical record identity. Its domain stays distinct; the value
/// alone confers no read, allocation or mutation authority.
pub enum RecordRef {
    Entity(EntityId),
    Relation(RelationId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ExistingRecordTarget {
    Entity(EntityId),
    Relation(RelationId),
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct RelationIdentity {
    pub partition_id: PartitionId,
    pub kind_id: KindId,
    pub source: EntityReference,
    pub target: EntityReference,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RelationScope {
    SamePartition,
    CrossPartition,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CrossContextEndpointClass {
    SamePartitionEndpoints,
    CrossPartitionEndpoints,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntitySpec {
    pub partition_id: PartitionId,
    pub kind_id: KindId,
    pub client_key: ClientKey,
    pub fields: AspectFieldPatch,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct CreatedEntityRef {
    pub partition_id: PartitionId,
    pub kind_id: KindId,
    pub client_key: ClientKey,
}

/// Exact owner-issued correspondence key for one relation creation intent.
///
/// Relation identity includes its declared endpoints because a relation
/// client key is only meaningful within its kind and endpoint intent. The
/// commit owner resolves this key to the allocated `RelationId`; callers must
/// not reconstruct that identity from allocator slots or read order.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct CreatedRelationRef {
    pub partition_id: PartitionId,
    pub kind_id: KindId,
    pub client_key: ClientKey,
    pub source: EntityReference,
    pub target: EntityReference,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum EntityReference {
    Existing(EntityId),
    Created(CreatedEntityRef),
}

impl EntityReference {
    pub fn partition_id(&self) -> PartitionId {
        match self {
            Self::Existing(entity_id) => entity_id.partition_id,
            Self::Created(created) => created.partition_id,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelationSpec {
    pub partition_id: PartitionId,
    pub kind_id: KindId,
    pub client_key: ClientKey,
    pub source: EntityReference,
    pub target: EntityReference,
    pub fields: AspectFieldPatch,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BulkMutationLocalityFootprint {
    pub touched_partitions: Arc<[PartitionId]>,
    pub cross_partition_relation_count: usize,
    pub entity_target_count: usize,
    pub relation_target_count: usize,
}

#[cfg(test)]
mod retained_bytes_tests {
    use super::*;
    use crate::transactions::data::intents::{
        CreateIntent, EntityMutationIntent, RevalidateEntityIntent,
    };
    use worth_foundational::facade::AspectValue;

    #[test]
    fn intent_retention_includes_field_values_and_client_key_backing() {
        let mut key = String::with_capacity(256);
        key.push_str("retained key");
        let mut text = String::with_capacity(8192);
        text.push_str("retained field");
        let expected_minimum = size_of::<MutationIntent>() + key.capacity() + text.capacity();
        let intent = MutationIntent::Create(CreateIntent::Entity(EntitySpec {
            partition_id: PartitionId::main(),
            kind_id: KindId(1),
            client_key: key.into(),
            fields: AspectFieldPatch::from_locator(
                crate::transactions::data::aspect_field_patch::planned_single_field_locator(
                    worth_foundational::facade::AspectKey::new("label").unwrap(),
                    worth_foundational::facade::FieldKey::new("text").unwrap(),
                ),
                AspectValue::String(worth_foundational::facade::InternedString::Raw(text)),
            ),
        }));
        assert!(intent.estimated_retained_bytes() >= expected_minimum);
    }

    #[test]
    fn intent_batch_reserves_spare_slots_and_counts_inline_intents_once() {
        let mut name = String::with_capacity(128);
        name.push_str("batch");
        let mut partition = String::with_capacity(64);
        partition.push_str("partition");
        let mut batch = WorkerIntentBatch::new(name).with_partition_key(partition);
        batch.intents.reserve_exact(12);
        let expected = size_of::<WorkerIntentBatch>()
            + batch.name.capacity()
            + batch.partition_key.as_ref().unwrap().capacity()
            + batch.intents.capacity() * size_of::<MutationIntent>();
        let intent =
            MutationIntent::Entity(EntityMutationIntent::Revalidate(RevalidateEntityIntent {
                entity_id: EntityId::new(PartitionId::main(), 2, 1),
            }));
        assert_eq!(
            intent.estimated_retained_bytes(),
            size_of::<MutationIntent>()
        );
        assert_eq!(batch.push(intent).estimated_retained_bytes(), expected);
    }
}
