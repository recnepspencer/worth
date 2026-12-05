use crate::contracts::identity::data::primitives::KindId;
use crate::contracts::identity::data::record_ids::{EntityId, RelationId};
use worth_foundational::facade::RelationDirection;
use worth_relational_storage::internal_port::storage::partition::AdjacencyDirection;

use super::{InvariantStateView, VisibleRelationMetadata};

impl InvariantStateView<'_> {
    pub fn outgoing_relations_for_entity(&self, entity: EntityId) -> Vec<RelationId> {
        self.visible_relation_ids(entity, true, |_| true)
    }

    pub(crate) fn visible_relation_ids(
        &self,
        entity: EntityId,
        outgoing: bool,
        mut allows: impl FnMut(KindId) -> bool,
    ) -> Vec<RelationId> {
        self.relation_candidates(entity, outgoing)
            .iter()
            .copied()
            .filter(|&id| {
                self.relation_metadata(id).is_some_and(|row| {
                    relation_endpoint(&row, outgoing) == entity && allows(row.kind_id)
                })
            })
            .collect()
    }

    pub(crate) fn kind_relation_ids(
        &self,
        kind: KindId,
        entity: EntityId,
        direction: RelationDirection,
        mut charge: impl FnMut(usize) -> bool,
    ) -> Option<Vec<RelationId>> {
        charge(1).then_some(())?;
        let outgoing = direction == RelationDirection::Outgoing;
        let direction = if outgoing {
            AdjacencyDirection::Outgoing
        } else {
            AdjacencyDirection::Incoming
        };
        let [selected, base] = self.kind_relation_candidate_layers(entity, kind, direction);
        charge(selected.len().saturating_add(base.len()).saturating_mul(3)).then_some(())?;
        let mut selected = selected.iter().copied().peekable();
        let mut base = base.iter().copied().peekable();
        // Both layers are sorted. Merge once so unchanged ids are resolved only
        // once, and let selected record metadata settle removals and retargets.
        Some(
            std::iter::from_fn(|| match (selected.peek(), base.peek()) {
                (Some(left), Some(right)) if left == right => {
                    base.next();
                    selected.next()
                }
                (Some(left), Some(right)) if left > right => base.next(),
                _ => selected.next().or_else(|| base.next()),
            })
            .filter(|&id| {
                self.relation_metadata(id).is_some_and(|row| {
                    row.kind_id == kind && relation_endpoint(&row, outgoing) == entity
                })
            })
            .collect(),
        )
    }

    pub(crate) fn relations_for_entity_observed<E>(
        &self,
        entity: EntityId,
        outgoing: bool,
        mut acquired: impl FnMut() -> Result<(), E>,
    ) -> Result<Vec<RelationId>, E> {
        let mut ids = Vec::new();
        for &id in self.relation_candidates(entity, outgoing).iter() {
            let Some(metadata) = self.relation_metadata(id) else {
                continue;
            };
            acquired()?;
            if relation_endpoint(&metadata, outgoing) == entity {
                ids.push(id);
            }
        }
        Ok(ids)
    }

    pub fn relation_candidates(
        &self,
        entity_id: EntityId,
        outgoing: bool,
    ) -> std::sync::Arc<[RelationId]> {
        let gather = || {
            self.selected
                .gather_relation_candidates(entity_id, outgoing)
        };
        match self.candidate_inputs() {
            Some((inputs, basis)) => {
                inputs.adjacency(*basis, self.version_id(), entity_id, outgoing, gather)
            }
            None => gather().into(),
        }
    }

    pub(crate) fn relation_candidate_count(&self, entity_id: EntityId, outgoing: bool) -> usize {
        let count = || self.selected.relation_candidate_count(entity_id, outgoing);
        match self.candidate_inputs() {
            Some((inputs, basis)) => {
                inputs.adjacency_count(*basis, self.version_id(), entity_id, outgoing, count)
            }
            None => count(),
        }
    }
}

fn relation_endpoint(row: &VisibleRelationMetadata, outgoing: bool) -> EntityId {
    if outgoing {
        row.source
    } else {
        row.target
    }
}
