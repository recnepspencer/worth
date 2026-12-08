use std::collections::BTreeMap;

use super::{PartitionAccess, PartitionMutationJournal, PartitionState};

type CommittedPartitions =
    BTreeMap<crate::identity::data::PartitionId, (PartitionState, PartitionMutationJournal)>;

static NO_PUBLICATIONS: CommittedPartitions = BTreeMap::new();

/// Borrow the exact owner-produced overlays and journals while sealing a root.
/// The root derives its own pin-free image from these edits and its predecessor.
#[derive(Debug)]
pub struct RelationalPublishedPartitionDelta<'draft> {
    publications: &'draft CommittedPartitions,
}

impl<'draft> RelationalPublishedPartitionDelta<'draft> {
    pub fn empty() -> Self {
        Self {
            publications: &NO_PUBLICATIONS,
        }
    }

    pub fn from_committed_partitions(committed_partitions: &'draft CommittedPartitions) -> Self {
        Self {
            publications: committed_partitions,
        }
    }

    pub fn partition_ids(&self) -> impl Iterator<Item = crate::identity::data::PartitionId> + '_ {
        self.publications.keys().copied()
    }

    pub fn len(&self) -> usize {
        self.publications.len()
    }

    pub fn is_empty(&self) -> bool {
        self.publications.is_empty()
    }

    pub fn publication(
        &self,
        partition_id: crate::identity::data::PartitionId,
    ) -> Option<(&PartitionState, &PartitionMutationJournal)> {
        self.publications
            .get(&partition_id)
            .map(|(partition, journal)| (partition, journal))
    }

    pub fn projected_partitions_from_access(
        &self,
        _lane: &crate::storage::substrate::maintenance::ReconstructionLane<'_>,
        current: &impl PartitionAccess,
    ) -> BTreeMap<crate::identity::data::PartitionId, PartitionState> {
        let mut projected = current
            .partition_ids()
            .into_iter()
            .filter_map(|partition_id| {
                current
                    .get_partition(partition_id)
                    .cloned()
                    .map(|partition| (partition_id, partition))
            })
            .collect::<BTreeMap<_, _>>();
        for (partition_id, (overlay, journal)) in self.publications {
            let mut partition = if let Some(current) = current.get_partition(*partition_id) {
                let mut partition = current.clone();
                partition.merge_overlay_from_owned(overlay, journal);
                partition
            } else {
                overlay.clone().project_new_region()
            };
            partition.clear_runtime_pin_counters();
            projected.insert(*partition_id, partition);
        }
        projected
    }
}

#[cfg(test)]
mod tests {
    use super::RelationalPublishedPartitionDelta;
    use crate::config::data::{AdjacencyBackend, AdjacencyPolicy};
    use crate::identity::data::{EntityId, KindId, PartitionId, VersionId};
    use crate::storage::overlay::{PartitionMutationJournal, PartitionState};
    use crate::storage::substrate::{
        EntityArena, EntityRecordKind, RecordKind, RelationArena, RelationEndpoints, RelationExtra,
        SlotInit,
    };
    use std::collections::BTreeMap;

    #[test]
    fn initial_root_projection_sparse_merges_partially_existing_partition() {
        crate::storage::residency::resident_history::with_reconstruction_fixture(|fixture_lane| {
            let partition_id = PartitionId(19);
            let policy = AdjacencyPolicy {
                backend: AdjacencyBackend::InlineSmallDegreeAdjacency,
                small_degree_inline_capacity: 4,
            };
            let mut current_partition = PartitionState {
                partition_id,
                adjacency_policy: policy.clone(),
                relation_overlay_is_sparse: false,
                entity_arena: EntityArena::with_capacity(1),
                relation_arena: RelationArena::with_capacity(8),
                adjacency: Default::default(),
                reverse_adjacency: Default::default(),
            };
            current_partition.relation_arena.push_slot(SlotInit {
                partition_id,
                kind_id: KindId(2),
                version_id: VersionId(1),
                extra: RelationExtra::from_unbudgeted_parts(
                    Some(RelationEndpoints {
                        source: EntityId::new(partition_id, 0, 1),
                        target: EntityId::new(partition_id, 1, 1),
                    }),
                    None,
                ),
            });
            let mut overlay = PartitionState {
                partition_id,
                adjacency_policy: policy,
                relation_overlay_is_sparse: false,
                entity_arena: EntityArena::with_capacity(1),
                relation_arena: RelationArena::with_capacity(0),
                adjacency: Default::default(),
                reverse_adjacency: Default::default(),
            };
            overlay.entity_arena.push_slot(SlotInit {
                partition_id,
                kind_id: KindId(1),
                version_id: VersionId(1),
                extra: EntityRecordKind::empty_extra(),
            });
            let mut journal = PartitionMutationJournal::default();
            journal.entity_slots.insert(0);
            let committed = BTreeMap::from([(partition_id, (overlay, journal))]);
            let delta = RelationalPublishedPartitionDelta::from_committed_partitions(&committed);

            let projected = delta.projected_partitions_from_access(
                fixture_lane,
                &BTreeMap::from([(partition_id, current_partition)]),
            );
            let projected = &projected[&partition_id];
            assert_eq!(projected.entity_arena.slot_count(), 1);
            assert_eq!(projected.relation_arena.slot_count(), 1);
        })
    }
}
