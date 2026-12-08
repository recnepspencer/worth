//! Full row data and prior independent projection preimages, without services.
use super::*;
use crate::identity::data::{EntityId, KindId, PartitionId, RelationId, VersionId};
use crate::storage::substrate::{
    EntityArena, EntityExtra, RelationArena, RelationEndpoints, RelationExtra, SlotInit,
};
use crate::symbols::data::StringInterner;
#[path = "tests/kind_oracle.rs"]
pub mod kind_oracle;
#[path = "tests/locality_helpers.rs"]
pub mod locality_helpers;
use worth_execution::{CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest};

fn partition() -> (PartitionState, StringInterner) {
    let mut partition = PartitionState {
        partition_id: PartitionId(1),
        adjacency_policy: crate::config::data::AdjacencyPolicy {
            backend: crate::config::data::AdjacencyBackend::InlineSmallDegreeAdjacency,
            small_degree_inline_capacity: 4,
        },
        relation_overlay_is_sparse: false,
        entity_arena: EntityArena::with_capacity(0),
        relation_arena: RelationArena::with_capacity(0),
        adjacency: Default::default(),
        reverse_adjacency: Default::default(),
    };
    for slot in 0..3 {
        partition
            .entity_arena
            .write_reserved_slot(
                SlotInit {
                    partition_id: partition.partition_id,
                    kind_id: KindId(1),
                    version_id: VersionId(1),
                    extra: EntityExtra::default(),
                },
                slot,
                1,
            )
            .unwrap();
        partition
            .adjacency
            .ensure(slot, &partition.adjacency_policy);
        partition
            .reverse_adjacency
            .ensure(slot, &partition.adjacency_policy);
    }
    let relation = RelationId::new(partition.partition_id, 2, 1);
    let mut extra = RelationExtra::default();
    extra.endpoints = Some(RelationEndpoints {
        source: EntityId::new(partition.partition_id, 0, 1),
        target: EntityId::new(partition.partition_id, 1, 1),
    });
    partition
        .relation_arena
        .write_reserved_slot(
            SlotInit {
                partition_id: partition.partition_id,
                kind_id: KindId(7),
                version_id: VersionId(1),
                extra: extra.clone(),
            },
            2,
            1,
        )
        .unwrap();
    extra.endpoints.as_mut().unwrap().source = EntityId::new(partition.partition_id, 2, 1);
    partition
        .relation_arena
        .apply_extra_update(2, extra, VersionId(2))
        .unwrap();
    partition
        .adjacency
        .get_mut(2)
        .unwrap()
        .insert(KindId(7), relation);
    partition
        .reverse_adjacency
        .get_mut(1)
        .unwrap()
        .insert(KindId(7), relation);
    let peer = RelationId::new(PartitionId(2), 9, 3);
    partition
        .adjacency
        .get_mut(0)
        .unwrap()
        .insert(KindId(8), peer);
    partition
        .reverse_adjacency
        .get_mut(2)
        .unwrap()
        .insert(KindId(8), peer);
    let mut symbols = StringInterner::default();
    let later = symbols.intern("z-last").unwrap();
    let earlier = symbols.intern("a-first").unwrap();
    let physical = partition.entity_arena.physical_index(0).unwrap();
    partition
        .entity_arena
        .aspect_versions
        .set(physical, [(later, 9), (earlier, 4)].into_iter().collect());
    (partition, symbols)
}

#[test]
fn controlled_full_region_matches_current_kind_preimages_and_truth() {
    crate::storage::residency::resident_history::with_reconstruction_fixture(|fixture_lane| {
        let (input, symbols) = partition();
        let original = input.clone();
        let expected_digest = original.authoritative_content_digest(&symbols).unwrap();
        let expected_hashed = original.entity_arena.slot_count()
            + original.relation_arena.slot_count()
            + original
                .entity_arena
                .metadata_history
                .iter()
                .map(|row| row.len())
                .sum::<usize>()
            + original
                .relation_arena
                .metadata_history
                .iter()
                .map(|row| row.len())
                .sum::<usize>()
            + original.entity_arena.live_bitset.stored_word_count()
            + original.entity_arena.reclaimable_bitset.stored_word_count()
            + original.relation_arena.live_bitset.stored_word_count()
            + original
                .relation_arena
                .reclaimable_bitset
                .stored_word_count()
            + original
                .adjacency
                .iter()
                .chain(original.reverse_adjacency.iter())
                .map(|(_, set)| set.current_ids().len())
                .sum::<usize>();
        let budget = SerialMemoryBudget::new(Some(8 * 1024 * 1024));
        let host =
            SerialRequest::from_memory(budget.clone(), CancellationSource::new().token(), None);
        let prepared = PreparedResidentRegion::initial(
            fixture_lane,
            &ExecutionRequest::serial(&host),
            input,
            &symbols,
        )
        .unwrap();
        assert_eq!(prepared.content_digest, expected_digest);
        assert_eq!(prepared.content_values_hashed, expected_hashed as u64);
        let actual_lease = prepared
            .retention
            .pin_lease(&crate::storage::residency::OperationResidency::new())
            .unwrap();
        let actual = &actual_lease.resident_region().partition;
        let old = &original;
        for (basis, expected) in [
            (
                crate::storage::partition::AdjacencyKindBasis::Current,
                prepared.kind_commitment.head,
            ),
            (
                crate::storage::partition::AdjacencyKindBasis::Historical,
                prepared.kind_commitment.history,
            ),
        ] {
            let projection = match basis {
                crate::storage::partition::AdjacencyKindBasis::Historical => {
                    crate::storage::residency::kind_projection::canonical_history(fixture_lane, old)
                        .unwrap()
                }
                crate::storage::partition::AdjacencyKindBasis::Current => {
                    crate::storage::residency::kind_projection::capture(fixture_lane, old, basis)
                        .unwrap()
                }
            };
            // Independent canonical v3 byte grammar; no production digest/index helper.
            assert_eq!(kind_oracle::digest(&projection), *expected.bytes());
        }
        let local = RelationId::new(actual.partition_id, 2, 1);
        assert!(actual
            .adjacency
            .get(0)
            .unwrap()
            .historical_kind_ids(KindId(7))
            .iter()
            .any(|id| *id == local));
        assert!(actual
            .adjacency
            .get(2)
            .unwrap()
            .historical_kind_ids(KindId(7))
            .iter()
            .any(|id| *id == local));
        assert_eq!(
            actual.relation_arena.metadata_history_at(2).unwrap().len(),
            old.relation_arena.metadata_history_at(2).unwrap().len()
        );
        drop(actual_lease);
        drop(prepared);
        assert_eq!(budget.charged_memory_bytes(), 0);
    })
}

#[test]
fn controlled_full_commitment_clone_retains_only_its_actual_node_backing() {
    crate::storage::residency::resident_history::with_reconstruction_fixture(|fixture_lane| {
        let (input, symbols) = partition();
        let unchanged_input = input.clone();
        let budget = SerialMemoryBudget::new(Some(8 * 1024 * 1024));
        let host =
            SerialRequest::from_memory(budget.clone(), CancellationSource::new().token(), None);
        let prepared = PreparedResidentRegion::initial(
            fixture_lane,
            &ExecutionRequest::serial(&host),
            input,
            &symbols,
        )
        .unwrap();
        let commitment_lease = prepared
            .retention
            .pin_lease(&crate::storage::residency::OperationResidency::new())
            .unwrap();
        let commitment = commitment_lease
            .resident_region()
            .commitment
            .as_ref()
            .unwrap()
            .clone();
        drop(commitment_lease);
        let expected = commitment.allocation_bytes();
        let original = commitment.digest(prepared.partition_id);
        assert!(expected > 0);
        assert!(budget.charged_memory_bytes() > expected);
        drop(prepared);
        assert_eq!(budget.charged_memory_bytes(), expected);
        assert_eq!(commitment.digest(unchanged_input.partition_id), original);
        drop(commitment);
        assert_eq!(budget.charged_memory_bytes(), 0);
        assert_eq!(unchanged_input.entity_arena.slot_count(), 3);
    })
}

#[path = "tests/created_slot_locality.rs"]
mod created_slot_locality;
#[path = "tests/incremental_locality.rs"]
pub mod incremental_locality;
use incremental_locality::publish_one_slot_and_assert;
type FullTestExecution<'a, 'b> = ExecutionRequest<'a, 'b>;

#[test]
fn ordinary_one_slot_incremental_publication_does_not_scan_prior_partition_with_live_overlay() {
    crate::storage::residency::resident_history::with_reconstruction_fixture(|fixture_lane| {
        use locality_helpers::{
            make_one_field_struct, make_stored_extra, make_struct_extra, seed_stored_partition,
            seed_struct_partition, stored_label_contract, struct_payload_contract,
        };
        use worth_foundational::facade::StoredValueText;

        let scalar_contract = stored_label_contract();
        let struct_contract = struct_payload_contract();
        let symbols = RuntimeSymbolTable::default();
        let lane = fixture_lane;

        // Independently scale untouched population (8 -> 128) and prior history depth (2 -> 24).
        for (population, history_depth) in [(8_usize, 2_u64), (128_usize, 2_u64), (8_usize, 24_u64)]
        {
            let budget = SerialMemoryBudget::new(Some(64 * 1024 * 1024));
            let host = SerialRequest::from_memory(budget, CancellationSource::new().token(), None);
            let execution = ExecutionRequest::serial(&host);

            // A. Fresh externally-cloned StoredValueText scalar + pre-existing seal alias.
            let (base, slot1_stored) =
                seed_stored_partition(&scalar_contract, population, history_depth);
            let initial =
                PreparedResidentRegion::initial(lane, &execution, base, &StringInterner::default())
                    .unwrap();
            let region_lease = initial
                .retention
                .pin_lease(&crate::storage::residency::OperationResidency::new())
                .unwrap();
            let region = region_lease.resident_region();
            let fresh_stored = StoredValueText::new(format!("fresh-{population}-{history_depth}"));
            let external_seal_holder = fresh_stored.clone();
            publish_one_slot_and_assert(
                &execution,
                &initial,
                region,
                make_stored_extra(&scalar_contract, fresh_stored),
                VersionId(history_depth + 10),
                &symbols,
                true,
                &format!("fresh scalar (pop={population}, hist={history_depth})"),
            );
            assert!(!external_seal_holder.is_empty());
            drop(external_seal_holder);
            if population == 8 && history_depth == 2 {
                publish_one_slot_and_assert(
                    &execution,
                    &initial,
                    region,
                    make_stored_extra(&scalar_contract, slot1_stored),
                    VersionId(history_depth + 11),
                    &symbols,
                    false,
                    "existing scalar seal alias",
                );
            }

            // B. Fresh externally-cloned whole StructAspectValue (inline scalar) + pre-existing struct alias.
            let (s_base, slot1_struct) =
                seed_struct_partition(&struct_contract, population, history_depth);
            let s_initial = PreparedResidentRegion::initial(
                lane,
                &execution,
                s_base,
                &StringInterner::default(),
            )
            .unwrap();
            let s_region_lease = s_initial
                .retention
                .pin_lease(&crate::storage::residency::OperationResidency::new())
                .unwrap();
            let s_region = s_region_lease.resident_region();
            let fresh_struct = make_one_field_struct(900_000 + population as u64 + history_depth);
            let external_struct_holder = fresh_struct.clone();
            publish_one_slot_and_assert(
                &execution,
                &s_initial,
                s_region,
                make_struct_extra(&struct_contract, fresh_struct),
                VersionId(history_depth + 10),
                &symbols,
                true,
                &format!("fresh cloned whole struct (pop={population}, hist={history_depth})"),
            );
            assert_eq!(external_struct_holder.len(), 1);
            drop(external_struct_holder);
            if population == 8 && history_depth == 2 {
                publish_one_slot_and_assert(
                    &execution,
                    &s_initial,
                    s_region,
                    make_struct_extra(&struct_contract, slot1_struct),
                    VersionId(history_depth + 11),
                    &symbols,
                    false,
                    "existing struct alias",
                );
            }
        }
    })
}

#[test]
fn journal_selected_symbol_changes_match_the_full_owner_delta() {
    use crate::storage::overlay::PartitionMutationJournal;

    let (previous, mut symbols) = partition();
    let symbol = symbols.intern("newly-authored-symbol").unwrap();
    let mut overlay = previous.clone();
    let new_slot = 90;
    overlay
        .entity_arena
        .write_reserved_slot(
            SlotInit {
                partition_id: previous.partition_id,
                kind_id: KindId(1),
                version_id: VersionId(3),
                extra: EntityExtra::default(),
            },
            new_slot,
            1,
        )
        .unwrap();

    for logical in [0, new_slot] {
        let row = overlay.entity_arena.physical_index(logical).unwrap();
        overlay
            .entity_arena
            .aspect_versions
            .set(row, [(symbol, 3)].into_iter().collect());
    }

    let mut journal = PartitionMutationJournal::default();
    journal.entity_slots.extend([0, new_slot]);
    let mut current = previous.clone();
    current.merge_overlay_from_owned(&overlay, &journal);
    let (expected_head, expected_owned, expected_prefixes) =
        crate::storage::residency::required_symbols::collect_delta(&previous, &current, None);
    let (head, owned, prefixes) = crate::storage::residency::required_symbols::collect_delta(
        &previous,
        &current,
        Some(&journal.entity_slots),
    );
    assert!(expected_head.ids.contains(&symbol));
    assert_eq!(head.ids, expected_head.ids);
    assert_eq!(head.visits, expected_head.visits);
    assert_eq!(owned.ids, expected_owned.ids);
    assert_eq!(owned.visits, expected_owned.visits);
    assert_eq!(prefixes, expected_prefixes);
}
