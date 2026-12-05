//! A created slot whose struct field keys are shared, not unique, and older
//! than the predecessor's seal (an installed layout's key texts) is proven
//! present in the predecessor by the newest prior record holding the key, not
//! by a search through every older record.
use super::locality_helpers::{assert_directed_ids, make_struct_extra, struct_payload_contract};
use crate::identity::data::{KindId, PartitionId, VersionId};
use crate::storage::overlay::PartitionState;
use crate::storage::substrate::extra_delta_resolved_carriers_on_current_thread as carriers;
use crate::storage::substrate::{
    EntityArena, EntityExtra, EntityRecordKind, RelationArena, SealedAllocationWatermarks, SlotInit,
};
use worth_foundational::facade::{AspectValue, FieldKey, StructAspectValue};

fn struct_extra(key: &FieldKey, count: u64) -> EntityExtra {
    let value = StructAspectValue::from_sorted_fields(
        vec![(key.clone(), AspectValue::UInt64(count))].into_boxed_slice(),
    )
    .unwrap();
    make_struct_extra(&struct_payload_contract(), value)
}

fn slot(extra: EntityExtra) -> SlotInit<EntityRecordKind> {
    SlotInit {
        partition_id: PartitionId(1),
        kind_id: KindId(1),
        version_id: VersionId(1),
        extra,
    }
}

/// `population` slots with their own key texts; the newest one was written
/// with the retained `layout` key, as the previous ordinary registration was.
fn seeded(population: usize, layout: &FieldKey) -> PartitionState {
    let mut base = PartitionState {
        partition_id: PartitionId(1),
        adjacency_policy: crate::config::data::AdjacencyPolicy {
            backend: crate::config::data::AdjacencyBackend::InlineSmallDegreeAdjacency,
            small_degree_inline_capacity: 4,
        },
        relation_overlay_is_sparse: false,
        entity_arena: EntityArena::with_capacity(population),
        relation_arena: RelationArena::with_capacity(0),
        adjacency: Default::default(),
        reverse_adjacency: Default::default(),
    };
    for index in 0..population - 1 {
        let own = FieldKey::new("count").unwrap();
        base.entity_arena
            .write_reserved_slot(slot(struct_extra(&own, index as u64)), index, 1)
            .unwrap();
    }
    base.entity_arena
        .write_reserved_slot(slot(struct_extra(layout, 7)), population - 1, 1)
        .unwrap();
    base
}

/// Updates the sealed predecessor's inventory by one created slot; returns how
/// many prior carriers the membership search opened.
fn created_slot_resolution(population: usize) -> u64 {
    let layout = FieldKey::new("count").unwrap();
    let previous = seeded(population, &layout);
    let prior = previous.allocation_inventory().unwrap();
    let sealed = SealedAllocationWatermarks::capture();
    let mut next = previous.clone();
    next.entity_arena
        .write_reserved_slot(slot(struct_extra(&layout, 9)), population, 1)
        .unwrap();
    let before = carriers();
    let (inventory, introduced) = next
        .allocation_inventory_and_introduced_since(&previous, prior, sealed)
        .unwrap();
    let opened = carriers() - before;
    assert_eq!(introduced, assert_directed_ids(&previous, &next, sealed));
    assert_eq!(inventory, next.allocation_inventory().unwrap());
    drop(layout);
    opened
}

#[test]
fn created_slot_sharing_a_retained_key_resolves_at_the_newest_prior_holder() {
    let small = created_slot_resolution(64);
    let large = created_slot_resolution(1_024);
    // `NewestFirstMembership.vector_newest_first`: the newest prior record
    // holds every unresolved key, so the search opens exactly that carrier.
    assert_eq!(
        (small, large),
        (1, 1),
        "the created slot's membership search must open only the newest prior holder"
    );
}
