use std::collections::BTreeSet;

use crate::identity::data::{EntityId, KindId, RelationId};
use crate::storage::partition::{AdjacencyDirection, AdjacencyIds};

use super::StructuralStateView;

impl StructuralStateView<'_> {
    // Pinned aggregate reads have one immutable root, including a retracted root.
    pub fn pinned_adjacency_revision<Stop>(
        &self,
        entity: EntityId,
        kind: KindId,
        direction: AdjacencyDirection,
        mut checkpoint: impl FnMut(u64) -> Result<(), Stop>,
    ) -> Result<Option<crate::identity::data::VersionId>, Stop> {
        let Some(partition) = self.state().get_current_partition(entity.partition_id) else {
            return Ok(None);
        };
        let table = partition.adjacency(direction);
        checkpoint(table.navigation_work_bound() as u64)?;
        let Some(entry) = table.get(entity.slot_index()) else {
            return Ok(None);
        };
        checkpoint(entry.structural_revision_navigation_work_bound() as u64)?;
        Ok(entry.structural_revision(kind))
    }

    /// O(log slots + log kinds + degree(kind)) navigation, plus the ordered
    /// answer's insertion work/backing. The kind memberships are carried by
    /// storage's synchronous Maintained owner, never reprojected by this read.
    pub fn try_kind_relation_candidates<Stop>(
        &self,
        entity: EntityId,
        kind: KindId,
        direction: AdjacencyDirection,
        mut prepare: impl FnMut(u64, u64) -> Result<(), Stop>,
    ) -> Result<BTreeSet<RelationId>, Stop> {
        let mut relations: BTreeSet<RelationId> = BTreeSet::new();
        for partition in self.adjacency_partitions(entity).into_iter().flatten() {
            let table = partition.adjacency(direction);
            prepare(table.navigation_work_bound() as u64, 0)?;
            if let Some(set) = table.get(entity.slot_index()) {
                prepare(set.navigation_work_bound() as u64, 0)?;
                let mut ids = set.kind_ids(kind).try_iter(&mut prepare)?;
                while let Some(&id) = ids.try_next(&mut prepare)? {
                    prepare(
                        1 + u64::from((relations.len() + 1).ilog2()),
                        (std::mem::size_of::<RelationId>() + 4 * std::mem::size_of::<usize>())
                            as u64,
                    )?;
                    relations.insert(id);
                }
            }
        }
        Ok(relations)
    }

    pub fn kind_relation_candidate_layers(
        &self,
        entity: EntityId,
        kind: KindId,
        direction: AdjacencyDirection,
    ) -> [AdjacencyIds<'_>; 2] {
        self.adjacency_partitions(entity).map(|partition| {
            partition
                .and_then(|partition| partition.adjacency(direction).get(entity.slot_index()))
                .map_or_else(AdjacencyIds::default, |set| set.kind_ids(kind))
        })
    }

    /// Candidate ids may appear in both layers. Resolve visibility against
    /// the selected state, including endpoint changes and tombstones.
    pub fn relation_candidate_layers(
        &self,
        entity: EntityId,
        outgoing: bool,
    ) -> impl Iterator<Item = AdjacencyIds<'_>> {
        self.adjacency_partitions(entity)
            .into_iter()
            .flatten()
            .map(move |partition| {
                if outgoing {
                    partition.outgoing_candidates(entity)
                } else {
                    partition.incoming_candidates(entity)
                }
            })
    }

    fn adjacency_partitions(
        &self,
        entity: EntityId,
    ) -> [Option<crate::storage::residency::RelationalRegionHeadView<'_>>; 2] {
        [
            self.state().get_current_partition(entity.partition_id),
            self.state().base_current_partition(entity.partition_id),
        ]
    }

    pub fn gather_relation_candidates(&self, entity: EntityId, outgoing: bool) -> Vec<RelationId> {
        self.relation_candidate_layers(entity, outgoing)
            .flat_map(|layer| layer.iter().copied())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    pub fn relation_candidate_count(&self, entity: EntityId, outgoing: bool) -> usize {
        self.relation_candidate_layers(entity, outgoing)
            .fold(0, |count, layer| count.saturating_add(layer.len()))
    }
}
