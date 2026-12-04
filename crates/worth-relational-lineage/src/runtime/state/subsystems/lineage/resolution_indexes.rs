use std::collections::BTreeSet;

use crate::contracts::history::data::coordinates::BranchId;
use crate::contracts::identity::data::primitives::LineageId;
use crate::contracts::identity::data::record_ids::EntityId;
use crate::contracts::lineage::data::events::LineageEventRecord;
use crate::contracts::lineage::data::graph::LineageNode;
use crate::lineage::tiered::CowMap;

#[derive(Debug, Clone, Default)]
pub(super) struct LineageResolutionIndexes {
    /// Every lineage each entity was bound to across restore epochs.
    entity_lineages: CowMap<EntityId, BTreeSet<LineageId>>,
    branch_event_positions: CowMap<BranchId, im::Vector<usize>>,
    branch_source_event_positions: CowMap<BranchId, CowMap<LineageId, Vec<usize>>>,
    branch_lineage_event_positions: CowMap<BranchId, CowMap<LineageId, Vec<usize>>>,
    source_event_branches: CowMap<LineageId, BTreeSet<BranchId>>,
    lineage_event_branches: CowMap<LineageId, BTreeSet<BranchId>>,
}

impl LineageResolutionIndexes {
    /// Records every lineage an entity holds: a restore rebinds the exact
    /// record to a fresh lineage, and cold demand may admit epochs in any
    /// order, so the set never depends on admission order.
    pub(super) fn record_node(&mut self, node: &LineageNode) {
        self.entity_lineages
            .get_or_default(&node.entity_id())
            .insert(node.lineage_id());
    }

    pub(super) fn append_event(&mut self, position: usize, event: &LineageEventRecord) {
        self.branch_event_positions
            .get_or_default(event.branch_id())
            .push_back(position);
        let source_positions = self
            .branch_source_event_positions
            .get_or_default(event.branch_id());
        for source in event.sources() {
            source_positions.get_or_default(source).push(position);
            self.source_event_branches
                .get_or_default(source)
                .insert(event.branch_id().clone());
        }
        let lineage_positions = self
            .branch_lineage_event_positions
            .get_or_default(event.branch_id());
        for lineage_id in event.sources().iter().chain(event.targets()) {
            lineage_positions.get_or_default(lineage_id).push(position);
            self.lineage_event_branches
                .get_or_default(lineage_id)
                .insert(event.branch_id().clone());
        }
    }

    pub(super) fn rebuild<'a>(
        &mut self,
        _lane: &crate::contracts::storage::substrate::maintenance::reconstruction::ReconstructionLane<'_>,
        nodes: impl IntoIterator<Item = &'a LineageNode>,
        events: impl IntoIterator<Item = &'a LineageEventRecord>,
    ) {
        *self = Self::default();
        for node in nodes {
            self.record_node(node);
        }
        for (position, event) in events.into_iter().enumerate() {
            self.append_event(position, event);
        }
    }

    pub(super) fn clear_events(&mut self) {
        let entity_lineages = std::mem::take(&mut self.entity_lineages);
        *self = Self {
            entity_lineages,
            ..Self::default()
        };
    }

    pub(super) fn has_branch_events(&self, branch_id: &BranchId) -> bool {
        self.branch_event_positions.contains_key(branch_id)
    }

    pub(super) fn branch_event_positions(
        &self,
        branch_id: &BranchId,
    ) -> impl Iterator<Item = usize> + use<'_> {
        self.branch_event_positions
            .get(branch_id)
            .into_iter()
            .flatten()
            .copied()
    }

    pub(super) fn branch_event_positions_for_sources(
        &self,
        branch_id: &BranchId,
        lineage_ids: &BTreeSet<LineageId>,
    ) -> BTreeSet<usize> {
        self.branch_source_event_positions
            .get(branch_id)
            .into_iter()
            .flat_map(|source_positions| {
                lineage_ids
                    .iter()
                    .filter_map(|lineage_id| source_positions.get(lineage_id))
            })
            .flat_map(|positions| positions.iter().copied())
            .collect()
    }

    pub(super) fn branch_event_positions_for_lineages(
        &self,
        branch_ids: &BTreeSet<BranchId>,
        lineage_ids: &BTreeSet<LineageId>,
        sources_only: bool,
    ) -> (BTreeSet<usize>, usize) {
        let mut positions = BTreeSet::new();
        let mut index_probe_count = 0;
        let branch_index = if sources_only {
            &self.branch_source_event_positions
        } else {
            &self.branch_lineage_event_positions
        };
        for branch_id in branch_ids {
            let Some(lineage_positions) = branch_index.get(branch_id) else {
                index_probe_count += lineage_ids.len();
                continue;
            };
            for lineage_id in lineage_ids {
                index_probe_count += 1;
                if let Some(event_positions) = lineage_positions.get(lineage_id) {
                    positions.extend(event_positions.iter().copied());
                }
            }
        }
        (positions, index_probe_count)
    }

    /// The entity's lineages, newest first.
    pub(super) fn lineages_for_entity(&self, entity_id: EntityId) -> (Vec<LineageId>, usize) {
        let lineages = self
            .entity_lineages
            .get(&entity_id)
            .map(|set| set.iter().rev().copied().collect())
            .unwrap_or_default();
        (lineages, 1)
    }

    pub(super) fn lineages_are_exclusive_to_branch(
        &self,
        lineage_ids: &BTreeSet<LineageId>,
        branch_id: &BranchId,
        sources_only: bool,
    ) -> (bool, usize) {
        let branch_index = if sources_only {
            &self.source_event_branches
        } else {
            &self.lineage_event_branches
        };
        (
            lineage_ids.iter().all(|lineage_id| {
                branch_index
                    .get(lineage_id)
                    .is_none_or(|branches| branches.len() == 1 && branches.contains(branch_id))
            }),
            lineage_ids.len(),
        )
    }
}
