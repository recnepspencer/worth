use std::hash::Hash;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

use dashmap::DashMap;

use crate::contracts::identity::data::primitives::{PartitionId, VersionId};
use crate::contracts::identity::data::record_ids::{EntityId, RelationId};
use crate::validation::engine::state_view::slot_resolution::AspectLocation;
use crate::validation::engine::state_view::{VisibleEntityMetadata, VisibleRelationMetadata};

use super::plan::{CandidateInputBasis, CandidateInputMaps, SharedCandidateInputs};

type Cells<K, V> = DashMap<K, Arc<OnceLock<V>>>;

impl SharedCandidateInputs {
    /// Count one physical read. With sharing, a map guard is held only long
    /// enough to find the per-key cell; the read executes outside the shard
    /// lock, while the cell still admits it exactly once.
    fn read<K: Eq + Hash, V: Clone>(
        &self,
        cells: impl FnOnce(&CandidateInputMaps) -> &Cells<K, V>,
        key: K,
        read: impl FnOnce() -> V,
        physical_reads: impl FnOnce(&super::plan::CandidateInputCounters) -> &AtomicUsize,
    ) -> V {
        let physical_reads = physical_reads(&self.counters);
        let Some(maps) = &self.shared else {
            physical_reads.fetch_add(1, Ordering::Relaxed);
            return read();
        };
        let map = cells(maps);
        let cell = match map.get(&key) {
            Some(entry) => Arc::clone(entry.value()),
            _ => map.entry(key).or_default().clone(),
        };
        let mut initialized = false;
        let value = cell
            .get_or_init(|| {
                initialized = true;
                physical_reads.fetch_add(1, Ordering::Relaxed);
                read()
            })
            .clone();
        if !initialized {
            self.counters.reuse_hits.fetch_add(1, Ordering::Relaxed);
        }
        value
    }

    pub(crate) fn touched_partitions(
        &self,
        basis: CandidateInputBasis,
        version: VersionId,
        read: impl FnOnce() -> Option<Vec<PartitionId>>,
    ) -> Option<Arc<[PartitionId]>> {
        self.read(
            |maps| &maps.touched_partitions,
            (basis, version),
            || read().map(Arc::from),
            |counters| &counters.touched_partition_gathers,
        )
    }

    pub(crate) fn touched_entity_slots(
        &self,
        basis: CandidateInputBasis,
        version: VersionId,
        partition: PartitionId,
        read: impl FnOnce() -> Option<Vec<usize>>,
    ) -> Option<Arc<[usize]>> {
        self.read(
            |maps| &maps.touched_entity_slots,
            (basis, version, partition),
            || read().map(Arc::from),
            |counters| &counters.touched_entity_slot_gathers,
        )
    }

    pub(crate) fn touched_relation_slots(
        &self,
        basis: CandidateInputBasis,
        version: VersionId,
        partition: PartitionId,
        read: impl FnOnce() -> Option<Vec<usize>>,
    ) -> Option<Arc<[usize]>> {
        self.read(
            |maps| &maps.touched_relation_slots,
            (basis, version, partition),
            || read().map(Arc::from),
            |counters| &counters.touched_relation_slot_gathers,
        )
    }

    pub(crate) fn touched_entities(
        &self,
        basis: CandidateInputBasis,
        version: VersionId,
        gather: impl FnOnce() -> Vec<EntityId>,
    ) -> Arc<[EntityId]> {
        self.read(
            |maps| &maps.touched_entities,
            (basis, version),
            || Arc::from(gather()),
            |counters| &counters.touched_entity_gathers,
        )
    }

    pub(crate) fn touched_relations(
        &self,
        basis: CandidateInputBasis,
        version: VersionId,
        gather: impl FnOnce() -> Vec<RelationId>,
    ) -> Arc<[RelationId]> {
        self.read(
            |maps| &maps.touched_relations,
            (basis, version),
            || Arc::from(gather()),
            |counters| &counters.touched_relation_gathers,
        )
    }

    pub(crate) fn entity_aspect(
        &self,
        basis: CandidateInputBasis,
        version: VersionId,
        id: EntityId,
        locate: impl FnOnce() -> Option<AspectLocation>,
    ) -> Option<AspectLocation> {
        self.read(
            |maps| &maps.entity_aspects,
            (basis, version, id),
            locate,
            |counters| &counters.entity_aspect_reads,
        )
    }

    pub(crate) fn relation_aspect(
        &self,
        basis: CandidateInputBasis,
        version: VersionId,
        id: RelationId,
        locate: impl FnOnce() -> Option<AspectLocation>,
    ) -> Option<AspectLocation> {
        self.read(
            |maps| &maps.relation_aspects,
            (basis, version, id),
            locate,
            |counters| &counters.relation_aspect_reads,
        )
    }

    pub(crate) fn adjacency_count(
        &self,
        basis: CandidateInputBasis,
        version: VersionId,
        id: EntityId,
        outgoing: bool,
        read: impl FnOnce() -> usize,
    ) -> usize {
        self.read(
            |maps| &maps.adjacency_counts,
            (basis, version, id, outgoing),
            read,
            |counters| &counters.adjacency_count_reads,
        )
    }

    pub(crate) fn entity(
        &self,
        basis: CandidateInputBasis,
        version: VersionId,
        id: EntityId,
        read: impl FnOnce() -> Option<VisibleEntityMetadata>,
    ) -> Option<VisibleEntityMetadata> {
        self.read(
            |maps| &maps.entities,
            (basis, version, id),
            read,
            |counters| &counters.entity_reads,
        )
    }

    pub(crate) fn relation(
        &self,
        basis: CandidateInputBasis,
        version: VersionId,
        id: RelationId,
        read: impl FnOnce() -> Option<VisibleRelationMetadata>,
    ) -> Option<VisibleRelationMetadata> {
        self.read(
            |maps| &maps.relations,
            (basis, version, id),
            read,
            |counters| &counters.relation_reads,
        )
    }

    pub(crate) fn adjacency(
        &self,
        basis: CandidateInputBasis,
        version: VersionId,
        id: EntityId,
        outgoing: bool,
        gather: impl FnOnce() -> Vec<RelationId>,
    ) -> Arc<[RelationId]> {
        let read = || {
            let ids: Arc<[RelationId]> = gather().into();
            self.counters
                .adjacency_relation_ids
                .fetch_add(ids.len(), Ordering::Relaxed);
            ids
        };
        self.read(
            |maps| &maps.adjacency,
            (basis, version, id, outgoing),
            read,
            |counters| &counters.adjacency_gathers,
        )
    }
}
