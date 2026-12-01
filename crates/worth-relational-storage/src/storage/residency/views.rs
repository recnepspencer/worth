pub mod consequence_materialization;
pub mod mutation_clone;
use super::ResidentRegion;
use crate::identity::data::{EntityId, RelationId};
use crate::storage::overlay::PartitionState;
use crate::storage::residency::chunked::slot_range::SlotDomain as Domain;
use crate::storage::substrate::{EntityRecordKind, RelationRecordKind, SlotView};

#[derive(Clone, Copy)]
pub struct RelationalRegionHeadView<'lease> {
    partition: &'lease PartitionState,
    /// Set for a sparse lease's view: questions it cannot answer record a miss.
    sparse: Option<super::sparse_lease::SparseProbe<'lease>>,
}
pub struct RelationalRegionFullView<'lease> {
    region: &'lease ResidentRegion,
}

impl<'lease> RelationalRegionHeadView<'lease> {
    pub fn adjacency(
        self,
        direction: crate::storage::partition::AdjacencyDirection,
    ) -> super::RelationalHeadAdjacencyTable<'lease> {
        super::RelationalHeadAdjacencyTable::new(direction.table(self.partition), self.sparse)
    }

    pub fn partition_id(&self) -> crate::identity::data::PartitionId {
        self.partition.partition_id
    }
    pub fn arena<K: crate::storage::substrate::RecordKind>(
        &self,
    ) -> super::RelationalRecordHeadArenaView<'lease, K> {
        let arena = K::arena(self.partition);
        let entity = std::ptr::addr_eq(arena, &self.partition.entity_arena);
        let domain = if entity {
            Domain::Entity
        } else {
            Domain::Relation
        };
        super::RelationalRecordHeadArenaView::new(arena, self.sparse.map(|probe| (probe, domain)))
    }
    pub fn relation_overlay_is_sparse(&self) -> bool {
        self.partition.relation_overlay_is_sparse
    }
    pub fn entity_record(
        &self,
        schema: &crate::schema::data::RelationalSchemaRegistry,
        id: EntityId,
    ) -> Option<crate::storage::data::EntityReadRecord> {
        if !self.admits(Domain::Entity, id.slot_index()) {
            return None;
        }
        crate::storage::partition::current_records::materialize_current_authoritative_entity_record(
            schema,
            self.partition,
            id.partition_id,
            id.slot_index(),
        )
        .filter(|record| id.generation.is_zero() || record.entity_id.generation == id.generation)
    }
    pub fn relation_record(
        &self,
        schema: &crate::schema::data::RelationalSchemaRegistry,
        id: RelationId,
    ) -> Option<crate::storage::data::RelationReadRecord> {
        if !self.admits(Domain::Relation, id.slot_index()) {
            return None;
        }
        crate::storage::partition::current_records::materialize_current_authoritative_relation_record(
            schema, self.partition, id.partition_id, id.slot_index(),
        ).filter(|record| id.generation.is_zero() || record.relation_id.generation == id.generation)
    }
    pub fn new(region: &'lease ResidentRegion) -> Self {
        Self::from_owned_partition(&region.partition)
    }
    pub fn from_owned_partition(partition: &'lease PartitionState) -> Self {
        Self {
            partition,
            sparse: None,
        }
    }
    pub(super) fn sparse(
        partition: &'lease PartitionState,
        probe: super::sparse_lease::SparseProbe<'lease>,
    ) -> Self {
        Self {
            partition,
            sparse: Some(probe),
        }
    }
    /// Whether this view answers about `slot`; a sparse view records a miss.
    fn admits(&self, domain: Domain, slot: usize) -> bool {
        self.sparse.is_none_or(|probe| probe.admits(domain, slot))
    }
    /// Whether this view answers a whole-region question. A sparse view
    /// records a miss instead, so its provisional round is discarded.
    pub(super) fn whole_region(&self) -> bool {
        self.sparse.inspect(|probe| probe.whole()).is_none()
    }
    /// The stored partition, for an owner restoring rows from this image.
    pub(crate) fn partition_state(&self) -> &'lease PartitionState {
        self.whole_region();
        self.partition
    }
    /// Live entity IDs of `kind` from this already-accepted head in canonical
    /// slot order, avoiding any cold directory fault or permanent adoption.
    pub fn entity_ids_of_kind(
        &self,
        kind: crate::identity::data::KindId,
    ) -> impl Iterator<Item = EntityId> + 'lease + use<'lease> {
        let partition = self.partition;
        let partition_id = partition.partition_id;
        let limit = if self.whole_region() { usize::MAX } else { 0 };
        partition
            .entity_arena
            .live_bitset
            .set_slots()
            .take(limit)
            .filter_map(move |slot| {
                let record = partition.entity_arena.get_slot(slot)?;
                (record.kind_id() == Some(kind))
                    .then(|| EntityId::new(partition_id, slot as u64, record.generation()))
            })
    }
    /// Live relation IDs of `kind` from this already-accepted head in canonical
    /// slot order, avoiding any cold directory fault or permanent adoption.
    pub fn relation_ids_of_kind(
        &self,
        kind: crate::identity::data::KindId,
    ) -> impl Iterator<Item = RelationId> + 'lease + use<'lease> {
        let partition = self.partition;
        let partition_id = partition.partition_id;
        let limit = if self.whole_region() { usize::MAX } else { 0 };
        partition
            .relation_arena
            .live_bitset
            .set_slots()
            .take(limit)
            .filter_map(move |slot| {
                let record = partition.relation_arena.get_slot(slot)?;
                (record.kind_id() == Some(kind))
                    .then(|| RelationId::new(partition_id, slot as u64, record.generation()))
            })
    }
    pub fn same_region_view(&self, other: Self) -> bool {
        std::ptr::eq(self.partition, other.partition)
    }

    pub fn entity_arena(&self) -> super::RelationalRecordHeadArenaView<'lease, EntityRecordKind> {
        self.arena::<EntityRecordKind>()
    }
    pub fn relation_arena(
        &self,
    ) -> super::RelationalRecordHeadArenaView<'lease, RelationRecordKind> {
        self.arena::<RelationRecordKind>()
    }
    pub fn entity(&self, id: EntityId) -> Option<SlotView<'lease, EntityRecordKind>> {
        self.entity_arena().get(&id)
    }
    pub fn relation(&self, id: RelationId) -> Option<SlotView<'lease, RelationRecordKind>> {
        self.relation_arena().get(&id)
    }
    pub fn outgoing(&self, id: EntityId) -> crate::storage::partition::AdjacencyIds<'lease> {
        if self.entity(id).is_none() {
            return Default::default();
        }
        self.outgoing_candidates(id)
    }
    pub fn outgoing_candidates(
        &self,
        id: EntityId,
    ) -> crate::storage::partition::AdjacencyIds<'lease> {
        if !self.admits(Domain::Entity, id.slot_index()) {
            return Default::default();
        }
        self.partition
            .adjacency
            .get(id.slot_index())
            .map(|set| set.current_ids())
            .unwrap_or_default()
    }
    pub fn incoming(&self, id: EntityId) -> crate::storage::partition::AdjacencyIds<'lease> {
        if self.entity(id).is_none() {
            return Default::default();
        }
        self.incoming_candidates(id)
    }
    pub fn incoming_candidates(
        &self,
        id: EntityId,
    ) -> crate::storage::partition::AdjacencyIds<'lease> {
        if !self.admits(Domain::Entity, id.slot_index()) {
            return Default::default();
        }
        self.partition
            .reverse_adjacency
            .get(id.slot_index())
            .map(|set| set.current_ids())
            .unwrap_or_default()
    }
}

impl<'lease> RelationalRegionFullView<'lease> {
    pub(super) fn new(region: &'lease ResidentRegion) -> Self {
        Self { region }
    }
    pub fn partition(&self) -> &'lease PartitionState {
        &self.region.partition
    }
    pub(super) fn commitment(&self) -> &'lease crate::storage::overlay::PartitionContentCommitment {
        self.region
            .commitment
            .as_ref()
            .expect("committed root has a content commitment")
    }
}

/// Receiver-scoped fixtures for the Relational unit courts.
#[doc(hidden)]
pub trait RelationalRegionFullViewFixturePort<'lease>: Sized {
    fn full_view_commitment_for_test(
        &self,
    ) -> &'lease crate::storage::overlay::PartitionContentCommitment;
}

impl<'lease> RelationalRegionFullViewFixturePort<'lease> for RelationalRegionFullView<'lease> {
    fn full_view_commitment_for_test(
        &self,
    ) -> &'lease crate::storage::overlay::PartitionContentCommitment {
        self.commitment()
    }
}
