//! Capture both endpoint images of changed relation identities.
use crate::contracts::identity::data::primitives::PartitionId;
use crate::contracts::identity::data::record_ids::{EntityId, RelationId};
use crate::validation::custom_rule::CustomInvariantWorkMeter;
use crate::validation::engine::state_view::{InvariantStateView, VisibleRelationMetadata};
use std::collections::BTreeSet;

pub(super) fn include_touched_endpoints(
    visible_entities: &mut BTreeSet<EntityId>,
    visible_relations: &BTreeSet<RelationId>,
    touched_partitions: &mut BTreeSet<PartitionId>,
    state_view: &InvariantStateView<'_>,
    before_image_view: Option<&InvariantStateView<'_>>,
    work: &CustomInvariantWorkMeter,
) {
    // Sparse overlays may omit, replace or hide one endpoint image. Neither
    // root's population is a substitute for these actual relation identities.
    for &relation_id in visible_relations {
        if !work.try_charge(1) {
            break;
        }
        if let Some(metadata) = state_view.relation_metadata(relation_id) {
            include_relation_metadata(visible_entities, touched_partitions, metadata);
        }
        if let Some(before_image) = before_image_view {
            if !work.try_charge(1) {
                break;
            }
            if let Some(metadata) = before_image.relation_metadata(relation_id) {
                include_relation_metadata(visible_entities, touched_partitions, metadata);
            }
        }
    }
}

fn include_relation_metadata(
    visible_entities: &mut BTreeSet<EntityId>,
    touched_partitions: &mut BTreeSet<PartitionId>,
    metadata: VisibleRelationMetadata,
) {
    visible_entities.insert(metadata.source);
    visible_entities.insert(metadata.target);
    touched_partitions.insert(metadata.relation_id.partition_id);
    touched_partitions.insert(metadata.source.partition_id);
    touched_partitions.insert(metadata.target.partition_id);
}
