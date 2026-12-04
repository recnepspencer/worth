//! Storage-owned mutation cloning preserves residency without lending history.
use super::RelationalRegionHeadView;
use crate::storage::overlay::{PartitionCloneMode, PartitionState};
use std::collections::BTreeSet;

impl RelationalRegionHeadView<'_> {
    pub fn clone_for_mutation(
        &self,
        mode: PartitionCloneMode,
        entity_slots: Option<&BTreeSet<usize>>,
        sparse_relations: bool,
    ) -> PartitionState {
        // A sparse lease clones only selected entities: its selected slots
        // must be decoded, and without a selection (a create needs no existing
        // payload) its decoded rows are every row an earlier read admitted. A
        // graph clone carries the loaded graph. The probe still records any
        // undeclared slot demand, and the journal limits layered publication.
        // A full clone still needs the entire region.
        if let Some(probe) = self.sparse {
            match (mode, entity_slots) {
                (PartitionCloneMode::EntityOnly, slots)
                | (PartitionCloneMode::GraphSparseEntities, slots) => {
                    for &slot in slots.into_iter().flatten() {
                        probe.admits(
                            crate::storage::residency::chunked::slot_range::SlotDomain::Entity,
                            slot,
                        );
                    }
                    if mode == PartitionCloneMode::GraphSparseEntities {
                        let mut overlay = self.partition.clone();
                        overlay.relation_overlay_is_sparse = true;
                        return overlay;
                    }
                }
                (PartitionCloneMode::Full, _) => probe.whole(),
            }
        }
        match (mode, entity_slots, sparse_relations) {
            (PartitionCloneMode::GraphSparseEntities, Some(slots), true) if !slots.is_empty() => {
                self.partition
                    .clone_graph_with_sparse_entity_slots_and_relation_shape(slots)
            }
            (PartitionCloneMode::EntityOnly, Some(slots), _) if !slots.is_empty() => {
                self.partition.clone_entity_slots_for_overlay(slots)
            }
            (PartitionCloneMode::GraphSparseEntities, Some(slots), _) if !slots.is_empty() => {
                self.partition.clone_graph_with_sparse_entity_slots(slots)
            }
            (PartitionCloneMode::GraphSparseEntities, None, true) => {
                self.partition.clone_graph_with_sparse_relation_shape()
            }
            _ => self.partition.clone_for_overlay(mode),
        }
    }
}
