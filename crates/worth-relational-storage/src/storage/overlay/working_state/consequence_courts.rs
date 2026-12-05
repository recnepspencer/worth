//! Sequential graph writers must not disguise an earlier omitted graph.
use super::*;
use crate::identity::data::{EntityId, KindId, RelationId, VersionId};
use crate::storage::substrate::{
    EntityArena, EntityRecordKind, RecordKind, RelationArena, RelationEndpoints, RelationExtra,
    SlotInit,
};
use std::collections::BTreeMap;

fn partition_with_link() -> PartitionState {
    let id = PartitionId(7);
    let policy = AdjacencyPolicy {
        backend: crate::config::data::AdjacencyBackend::InlineSmallDegreeAdjacency,
        small_degree_inline_capacity: 4,
    };
    let mut partition = PartitionState {
        partition_id: id,
        adjacency_policy: policy.clone(),
        relation_overlay_is_sparse: false,
        entity_arena: EntityArena::with_capacity(2),
        relation_arena: RelationArena::with_capacity(0),
        adjacency: Default::default(),
        reverse_adjacency: Default::default(),
    };
    for _ in 0..2 {
        let _ = partition.entity_arena.push_slot(SlotInit {
            partition_id: id,
            kind_id: KindId(1),
            version_id: VersionId(1),
            extra: EntityRecordKind::empty_extra(),
        });
    }
    let _ = partition.relation_arena.push_slot(SlotInit {
        partition_id: id,
        kind_id: KindId(2),
        version_id: VersionId(1),
        extra: {
            let mut extra = RelationExtra::from_unbudgeted_parts(None, None);
            extra.endpoints = Some(RelationEndpoints {
                source: EntityId::new(id, 0, 1),
                target: EntityId::new(id, 1, 1),
            });
            extra
        },
    });
    let claim = RelationId::new(id, 0, 1);
    partition
        .adjacency
        .ensure(0, &policy)
        .insert(KindId(2), claim);
    partition
        .reverse_adjacency
        .ensure(1, &policy)
        .insert(KindId(2), claim);
    partition
}

#[test]
fn consequence_demand_recovers_untouched_adjacency_after_sequential_promotion() {
    let partition = partition_with_link();
    let id = partition.partition_id;
    let policy = partition.adjacency_policy.clone();
    let claim = RelationId::new(id, 0, 1);
    let base = BTreeMap::from([(id, partition)]);
    let mut earlier = WorkingState::from_touched_partitions(
        &base,
        [id],
        policy.clone(),
        PartitionCloneMode::EntityOnly,
    );
    let later = WorkingState::from_touched_partitions(
        &base,
        [id],
        policy,
        PartitionCloneMode::GraphSparseEntities,
    );
    earlier.adopt_sequential_apply_using(later, None).unwrap();
    assert!(earlier.partitions[&id].reverse_adjacency.get(1).is_none());
    earlier
        .materialize_consequence_records(
            &base,
            &[id].into(),
            &[EntityId::new(id, 1, 1)].into(),
            &Default::default(),
            |_, _| Ok::<_, ()>(()),
        )
        .unwrap();
    let recovered = &earlier.partitions[&id];
    assert_eq!(
        recovered
            .adjacency
            .get(0)
            .unwrap()
            .current_kind_ids(KindId(2))
            .to_vec(),
        [claim]
    );
    assert_eq!(
        recovered
            .reverse_adjacency
            .get(1)
            .unwrap()
            .current_kind_ids(KindId(2))
            .to_vec(),
        [claim]
    );
}

#[test]
fn staged_relation_creation_preserves_rows_needed_by_funded_consequences() {
    use crate::execution::denial_cause::RelationalExecutionDenialCause as Cause;

    let partition = partition_with_link();
    let id = partition.partition_id;
    let policy = partition.adjacency_policy.clone();
    let base = BTreeMap::from([(id, partition)]);
    let mut earlier = WorkingState::from_touched_partitions(
        &base,
        [id],
        policy.clone(),
        PartitionCloneMode::EntityOnly,
    );
    let mut later = WorkingState::from_touched_partitions(
        &base,
        [id],
        policy,
        PartitionCloneMode::GraphSparseEntities,
    );
    let retained = RelationId::new(id, 0, 1);
    let (slot, generation, _) = later
        .get_partition_mut(id)
        .relation_arena
        .push_slot(SlotInit {
            partition_id: id,
            kind_id: KindId(2),
            version_id: VersionId(2),
            extra: RelationExtra::from_unbudgeted_parts(
                Some(RelationEndpoints {
                    source: EntityId::new(id, 1, 1),
                    target: EntityId::new(id, 0, 1),
                }),
                None,
            ),
        });
    let created = RelationId::new(id, slot as u64, generation);
    later.mark_relation_slot_touched(id, slot);

    earlier.adopt_sequential_apply_using(later, None).unwrap();
    let mut remaining = 64 * 1024_u64;
    earlier
        .materialize_consequence_records(
            &base,
            &[id].into(),
            &Default::default(),
            &[retained].into(),
            |_, bytes| -> Result<(), Cause> {
                let bytes = bytes.ok_or(Cause::ChargedBytesOverflow)?;
                remaining = remaining
                    .checked_sub(bytes)
                    .ok_or(Cause::DeclaredMemoryExhausted {
                        requested: bytes,
                        admitted: remaining,
                    })?;
                Ok(())
            },
        )
        .expect("the staged relation image can fund and materialize the retained consequence row");

    let arena = &earlier.partitions[&id].relation_arena;
    assert!(arena.contains_live_id(&retained));
    assert!(arena.contains_live_id(&created));
}
