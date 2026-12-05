//! Consequence storage after a staged writer promotes an entity-only overlay.
use super::*;
use crate::execution::denial_cause::RelationalExecutionDenialCause as Cause;
use crate::identity::data::{EntityId, KindId, RelationId, VersionId};
use crate::storage::substrate::{
    EntityRecordKind, RecordKind, RelationEndpoints, RelationExtra, SlotInit,
};
use std::collections::BTreeMap;

fn add_link(partition: &mut PartitionState, source: u64, target: u64) -> RelationId {
    let id = partition.partition_id;
    let (slot, generation, _) = partition.relation_arena.push_slot(SlotInit {
        partition_id: id,
        kind_id: KindId(2),
        version_id: VersionId(1),
        extra: RelationExtra::from_unbudgeted_parts(
            Some(RelationEndpoints {
                source: EntityId::new(id, source, 1),
                target: EntityId::new(id, target, 1),
            }),
            None,
        ),
    });
    let link = RelationId::new(id, slot as u64, generation);
    for (table, anchor) in [
        (&mut partition.adjacency, source),
        (&mut partition.reverse_adjacency, target),
    ] {
        table
            .ensure(anchor as usize, &partition.adjacency_policy)
            .insert(KindId(2), link);
    }
    link
}

#[test]
fn staged_overlays_preserve_rows_and_adjacency_needed_by_consequences() {
    let id = PartitionId(7);
    let policy = AdjacencyPolicy {
        backend: crate::config::data::AdjacencyBackend::InlineSmallDegreeAdjacency,
        small_degree_inline_capacity: 4,
    };
    let mut partition = PartitionState::empty(id, policy.clone());
    for _ in 0..2 {
        partition.entity_arena.push_slot(SlotInit {
            partition_id: id,
            kind_id: KindId(1),
            version_id: VersionId(1),
            extra: EntityRecordKind::empty_extra(),
        });
    }
    let retained = add_link(&mut partition, 0, 1);
    let base = BTreeMap::from([(id, partition)]);
    let overlay = |mode| WorkingState::from_touched_partitions(&base, [id], policy.clone(), mode);

    for creates_link in [false, true] {
        let mut earlier = overlay(PartitionCloneMode::EntityOnly);
        let mut later = overlay(PartitionCloneMode::GraphSparseEntities);
        let created = creates_link.then(|| {
            let link = add_link(later.get_partition_mut(id), 1, 0);
            let journal = later.mutation_journal.get_mut(&id).unwrap();
            journal.relation_slots.insert(link.slot_index());
            journal.adjacency_slots.insert(1);
            journal.reverse_adjacency_slots.insert(0);
            link
        });
        earlier.adopt_sequential_apply_using(later, None).unwrap();
        assert!(earlier.partitions[&id].reverse_adjacency.get(1).is_none());
        let mut remaining = 128 * 1024_u64;
        earlier
            .materialize_consequence_records(
                &base,
                &[id].into(),
                &[EntityId::new(id, 1, 1)].into(),
                &[retained].into(),
                |_, bytes| -> Result<(), Cause> {
                    let bytes = bytes.ok_or(Cause::ChargedBytesOverflow)?;
                    remaining =
                        remaining
                            .checked_sub(bytes)
                            .ok_or(Cause::DeclaredMemoryExhausted {
                                requested: bytes,
                                admitted: remaining,
                            })?;
                    Ok(())
                },
            )
            .expect("the staged image can fund the retained consequence row");
        let recovered = &earlier.partitions[&id];
        for (table, slot) in [(&recovered.adjacency, 0), (&recovered.reverse_adjacency, 1)] {
            assert_eq!(
                table
                    .get(slot)
                    .unwrap()
                    .current_kind_ids(KindId(2))
                    .to_vec(),
                [retained]
            );
        }
        for link in [Some(retained), created].into_iter().flatten() {
            assert!(recovered.relation_arena.contains_live_id(&link));
        }
    }
}
