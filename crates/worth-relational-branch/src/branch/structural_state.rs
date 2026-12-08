//! Exact structural reads over the selected native partitions and version.
use crate::storage::overlay::CurrentPartitionAccess;
use crate::storage::residency::RelationalRecordHeadArenaView;
use crate::storage::substrate::{EntityRecordKind, HistoricalMetadata, RelationRecordKind};

pub mod aspect_state;
pub mod logical_slots;
pub mod slot_resolution;
pub mod structural_adjacency;

#[derive(Clone)]
pub struct StructuralStateView<'state> {
    state: &'state dyn CurrentPartitionAccess,
    version_id: crate::identity::data::VersionId,
}

impl<'state> StructuralStateView<'state> {
    pub fn new(
        state: &'state dyn CurrentPartitionAccess,
        version_id: crate::identity::data::VersionId,
    ) -> Self {
        Self { state, version_id }
    }

    pub fn state(&self) -> &'state dyn CurrentPartitionAccess {
        self.state
    }

    pub fn version_id(&self) -> crate::identity::data::VersionId {
        self.version_id
    }

    pub fn entity_metadata(
        &self,
        entity_id: crate::identity::data::EntityId,
    ) -> Option<VisibleEntityMetadata> {
        let metadata = crate::storage::overlay::record_observation::observe_entity_metadata(
            self.state,
            entity_id,
            self.version_id,
        )?;
        Some(VisibleEntityMetadata::from_row(
            entity_id.partition_id,
            entity_id.slot_index(),
            metadata,
        ))
    }

    pub fn entity_metadata_at(
        &self,
        arena: &RelationalRecordHeadArenaView<'state, EntityRecordKind>,
        partition_id: crate::identity::data::PartitionId,
        slot: usize,
    ) -> Option<VisibleEntityMetadata> {
        let metadata = arena
            .current_metadata_at(slot)
            .filter(|metadata| self.metadata_is_visible(*metadata))?;
        Some(VisibleEntityMetadata::from_row(
            partition_id,
            slot,
            metadata,
        ))
    }

    pub fn entity_metadata_for_slot(
        &self,
        partition_id: crate::identity::data::PartitionId,
        slot: usize,
    ) -> Option<VisibleEntityMetadata> {
        let partition = self.entity_partition_for_slot(partition_id, slot)?;
        self.entity_metadata_at(&partition.entity_arena(), partition_id, slot)
    }

    pub fn relation_metadata(
        &self,
        relation_id: crate::identity::data::RelationId,
    ) -> Option<VisibleRelationMetadata> {
        let metadata = crate::storage::overlay::record_observation::observe_relation_metadata(
            self.state,
            relation_id,
            self.version_id,
        )?;
        Some(VisibleRelationMetadata::from_row(
            relation_id.partition_id,
            relation_id.slot_index(),
            metadata,
        ))
    }

    pub fn relation_metadata_at(
        &self,
        arena: &RelationalRecordHeadArenaView<'state, RelationRecordKind>,
        partition_id: crate::identity::data::PartitionId,
        slot: usize,
    ) -> Option<VisibleRelationMetadata> {
        let metadata = arena
            .current_metadata_at(slot)
            .filter(|metadata| self.metadata_is_visible(*metadata))?;
        Some(VisibleRelationMetadata::from_row(
            partition_id,
            slot,
            metadata,
        ))
    }

    pub fn relation_metadata_for_slot(
        &self,
        partition_id: crate::identity::data::PartitionId,
        slot: usize,
    ) -> Option<VisibleRelationMetadata> {
        let partition = self.relation_partition_for_slot(partition_id, slot)?;
        self.relation_metadata_at(&partition.relation_arena(), partition_id, slot)
    }

    pub fn metadata_is_visible<T: HistoricalMetadata>(&self, metadata: &T) -> bool {
        crate::storage::overlay::record_observation::metadata_is_visible(metadata, self.version_id)
    }
}

#[derive(Debug, Clone)]
pub struct VisibleEntityMetadata {
    pub revision: crate::identity::data::VersionId,
    pub entity_id: crate::identity::data::EntityId,
    pub kind_id: crate::identity::data::KindId,
}

#[derive(Debug, Clone)]
pub struct VisibleRelationMetadata {
    pub relation_id: crate::identity::data::RelationId,
    pub kind_id: crate::identity::data::KindId,
    pub source: crate::identity::data::EntityId,
    pub target: crate::identity::data::EntityId,
}

impl VisibleEntityMetadata {
    fn from_row(
        partition_id: crate::identity::data::PartitionId,
        slot: usize,
        metadata: &crate::storage::substrate::VersionedEntityMetadata,
    ) -> Self {
        Self {
            entity_id: crate::identity::data::EntityId::new(
                partition_id,
                slot as u64,
                metadata.generation,
            ),
            kind_id: metadata.kind_id,
            revision: metadata.effective_at,
        }
    }
}

impl VisibleRelationMetadata {
    fn from_row(
        partition_id: crate::identity::data::PartitionId,
        slot: usize,
        metadata: &crate::storage::substrate::VersionedRelationMetadata,
    ) -> Self {
        Self {
            relation_id: crate::identity::data::RelationId::new(
                partition_id,
                slot as u64,
                metadata.generation,
            ),
            kind_id: metadata.kind_id,
            source: metadata.endpoints.source,
            target: metadata.endpoints.target,
        }
    }
}
