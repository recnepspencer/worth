//! Adopt producer-authenticated histories and compare against complete rows.
use worth_relational_branch::internal_port::branch::root::capture::reconstruction_fixture::PartitionContentOracle as _;
use worth_relational_storage::internal_port::storage::substrate::record_arena::arena::slot_lifecycle::RecordArenaFixturePort as _;
use worth_relational_storage::internal_port::storage::substrate::record_arena::arena::slot_lifecycle::metadata::RecordArenaFixturePort as _;
use super::*;
use worth_relational_contracts::internal_port::identity::data::primitives::VersionId;
use worth_relational_storage::internal_port::storage::overlay::partition_content::PartitionContentDigestError;
use worth_relational_storage::internal_port::storage::overlay::partition::{PartitionMutationJournal, PartitionState};
use worth_relational_storage::internal_port::storage::substrate::record_arena::arena::{EntityArena, SlotInit};
use worth_relational_storage::internal_port::storage::substrate::record_arena::values::extra::EntityExtra;
use std::collections::BTreeSet;

#[test]
fn replacing_a_prefix_in_either_direction_reseeds_only_the_selected_history() {
    let fixture = region_with_history();
    let request = worth_harness::facade::execution_fixture::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&request);
    let first = fixture
        .cold
        .read_head(fixture.cold.source.as_ref().unwrap(), execution, 1 << 24)
        .unwrap();
    let full = fixture
        .cold
        .read_full(
            fixture.cold.source.as_ref().unwrap(),
            &first,
            execution,
            1 << 24,
        )
        .unwrap();
    let mut later = full.partition.clone();
    let slot = fixture.entity.slot_index();
    let extra = later.entity_arena.get_slot(slot).unwrap().extra().clone();
    later
        .entity_arena
        .apply_extra_update_for_test(slot, extra, VersionId(2_000))
        .expect("fixture slot is materialized");
    let (other_cold, other_source) = recapture(&fixture.cold, &later);
    let second = other_cold
        .read_head(other_cold.source.as_ref().unwrap(), execution, 1 << 24)
        .unwrap();
    let symbols = fixture.cold.symbols.interner_snapshot();
    let selected = BTreeSet::from([slot]);
    let journal = PartitionMutationJournal {
        entity_slots: selected.iter().copied().collect(),
        ..Default::default()
    };
    let mut head = first.partition.clone();
    let mut oracle = full.partition.clone();
    let mut commitment = first.commitment.clone().unwrap();
    for (source, complete) in [
        (&second.partition, &later),
        (&first.partition, &full.partition),
        (&second.partition, &later),
        (&later, &later),
        (&second.partition, &later),
    ] {
        let previous = head.clone();
        head.entity_arena
            .merge_slots_from_owned(&mut source.entity_arena.clone(), &selected);
        oracle
            .entity_arena
            .merge_slots_from_owned(&mut complete.entity_arena.clone(), &selected);
        let (next, _) = PartitionContentCommitment::maintain(
            &head,
            &symbols,
            (&commitment, &previous, &journal),
        )
        .unwrap();
        assert_content(&head, &oracle, &symbols, &next);
        commitment = next;
    }
    let previous = head.clone();
    let extra = head.entity_arena.get_slot(slot).unwrap().extra().clone();
    head.entity_arena
        .apply_extra_update_for_test(slot, extra.clone(), VersionId(3_000))
        .expect("fixture slot is materialized");
    oracle
        .entity_arena
        .apply_extra_update_for_test(slot, extra, VersionId(3_000))
        .expect("fixture slot is materialized");
    let (next, _) =
        PartitionContentCommitment::maintain(&head, &symbols, (&commitment, &previous, &journal))
            .unwrap();
    assert_content(&head, &oracle, &symbols, &next);
    assert_eq!(fixture.source.history_reads.load(Ordering::SeqCst), 1);
    assert_eq!(other_source.history_reads.load(Ordering::SeqCst), 0);
}

#[test]
fn removing_a_prefix_discards_its_opaque_tree_before_rematerialization() {
    let fixture = region_with_history();
    let request = worth_harness::facade::execution_fixture::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&request);
    let head = fixture
        .cold
        .read_head(fixture.cold.source.as_ref().unwrap(), execution, 1 << 24)
        .unwrap();
    let full = fixture
        .cold
        .read_full(
            fixture.cold.source.as_ref().unwrap(),
            &head,
            execution,
            1 << 24,
        )
        .unwrap();
    let symbols = fixture.cold.symbols.interner_snapshot();
    assert_eq!(
        head.partition.partition_content_digest_for_test(&symbols),
        Err(PartitionContentDigestError::InvalidHistoryCoverage)
    );
    let slot = fixture.entity.slot_index();
    let journal = PartitionMutationJournal {
        entity_slots: [slot].into_iter().collect(),
        ..Default::default()
    };
    let mut written = head.partition.clone();
    let mut oracle = full.partition.clone();
    written
        .entity_arena
        .suspend_materialization_for_test(slot)
        .unwrap();
    oracle
        .entity_arena
        .suspend_materialization_for_test(slot)
        .unwrap();
    let (suspended, _) = PartitionContentCommitment::maintain(
        &written,
        &symbols,
        (head.commitment.as_ref().unwrap(), &head.partition, &journal),
    )
    .unwrap();
    assert_content(&written, &oracle, &symbols, &suspended);
    let previous = written.clone();
    let extra = head
        .partition
        .entity_arena
        .get_slot(slot)
        .unwrap()
        .extra()
        .clone();
    for partition in [&mut written, &mut oracle] {
        partition
            .entity_arena
            .rematerialize_for_test(&fixture.entity, KindId(1), VersionId(2_000), extra.clone())
            .unwrap();
    }
    let (rematerialized, _) =
        PartitionContentCommitment::maintain(&written, &symbols, (&suspended, &previous, &journal))
            .unwrap();
    assert_content(&written, &oracle, &symbols, &rematerialized);
}

#[test]
fn an_adopted_opening_is_independent_of_the_destination_physical_row() {
    worth_relational_branch::internal_port::branch::root::capture::with_reconstruction_fixture_for_test(|fixture_lane| {
        let fixture = region_with_history();
        let request = worth_harness::facade::execution_fixture::serial_request();
        let execution = &worth_execution::ExecutionRequest::serial(&request);
        let head = fixture
            .cold
            .read_head(fixture.cold.source.as_ref().unwrap(), execution, 1 << 24)
            .unwrap();
        let full = fixture
            .cold
            .read_full(
                fixture.cold.source.as_ref().unwrap(),
                &head,
                execution,
                1 << 24,
            )
            .unwrap();
        let symbols = fixture.cold.symbols.interner_snapshot();
        let mut destination = head.partition.clone();
        destination.entity_arena = EntityArena::with_capacity(0);
        destination
            .entity_arena
            .write_reserved_slot_for_test(
                SlotInit {
                    partition_id: fixture.entity.partition_id,
                    kind_id: KindId(1),
                    version_id: VersionId(2_000),
                    extra: EntityExtra::default(),
                },
                90,
                1,
            )
            .unwrap();
        let mut oracle = destination.clone();
        oracle.relation_arena = full.partition.relation_arena.clone();
        let selected = BTreeSet::from([fixture.entity.slot_index()]);
        destination
            .entity_arena
            .merge_slots_from_owned(&mut head.partition.entity_arena.clone(), &selected);
        oracle
            .entity_arena
            .merge_slots_from_owned(&mut full.partition.entity_arena.clone(), &selected);
        let physical = destination
            .entity_arena
            .physical_index(fixture.entity.slot_index())
            .unwrap();
        assert_ne!(
            physical,
            destination.entity_arena.history_prefixes[physical]
                .as_ref()
                .unwrap()
                .row_index
        );
        let (commitment, _) = PartitionContentCommitment::capture_layered(
            fixture_lane,
            &worth_execution::ExecutionRequest::serial(
                &worth_harness::facade::execution_fixture::serial_request(),
            ),
            &destination,
            &symbols,
        )
        .unwrap();
        assert_content(&destination, &oracle, &symbols, &commitment);
    })
}

#[test]
fn relation_adoption_and_append_publication_the_independent_entity_prefixes() {
    let fixture = region_with_history();
    let request = worth_harness::facade::execution_fixture::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&request);
    let first = fixture
        .cold
        .read_head(fixture.cold.source.as_ref().unwrap(), execution, 1 << 24)
        .unwrap();
    let full = fixture
        .cold
        .read_full(
            fixture.cold.source.as_ref().unwrap(),
            &first,
            execution,
            1 << 24,
        )
        .unwrap();
    let mut later = full.partition.clone();
    let slot = fixture.relation.slot_index();
    let extra = later.relation_arena.get_slot(slot).unwrap().extra().clone();
    later
        .relation_arena
        .apply_extra_update_for_test(slot, extra, VersionId(2_000))
        .expect("fixture slot is materialized");
    let (cold, source) = recapture(&fixture.cold, &later);
    let second = cold
        .read_head(cold.source.as_ref().unwrap(), execution, 1 << 24)
        .unwrap();
    let symbols = fixture.cold.symbols.interner_snapshot();
    let selected = BTreeSet::from([slot]);
    let journal = PartitionMutationJournal {
        relation_slots: selected.iter().copied().collect(),
        ..Default::default()
    };
    let mut head = first.partition.clone();
    let mut oracle = full.partition.clone();
    head.relation_arena
        .merge_slots_from_owned(&mut second.partition.relation_arena.clone(), &selected);
    oracle
        .relation_arena
        .merge_slots_from_owned(&mut later.relation_arena.clone(), &selected);
    let (adopted, _) = PartitionContentCommitment::maintain(
        &head,
        &symbols,
        (
            first.commitment.as_ref().unwrap(),
            &first.partition,
            &journal,
        ),
    )
    .unwrap();
    assert_content(&head, &oracle, &symbols, &adopted);
    let previous = head.clone();
    let extra = head.relation_arena.get_slot(slot).unwrap().extra().clone();
    head.relation_arena
        .apply_extra_update_for_test(slot, extra.clone(), VersionId(3_000))
        .expect("fixture slot is materialized");
    oracle
        .relation_arena
        .apply_extra_update_for_test(slot, extra, VersionId(3_000))
        .expect("fixture slot is materialized");
    let (appended, _) =
        PartitionContentCommitment::maintain(&head, &symbols, (&adopted, &previous, &journal))
            .unwrap();
    assert_content(&head, &oracle, &symbols, &appended);
    assert_eq!(source.history_reads.load(Ordering::SeqCst), 0);
}

pub(super) fn recapture(
    cold: &RelationalColdRegion,
    partition: &PartitionState,
) -> (RelationalColdRegion, Arc<CountedSource>) {
    worth_relational_branch::internal_port::branch::root::capture::with_reconstruction_fixture_for_test(|fixture_lane| {
        let request = worth_harness::facade::execution_fixture::serial_request();
        let execution = &worth_execution::ExecutionRequest::serial(&request);
        let symbols = cold.symbols.interner_snapshot();
        let (commitment, _) = PartitionContentCommitment::capture(
            fixture_lane,
            &worth_execution::ExecutionRequest::serial(
                &worth_harness::facade::execution_fixture::serial_request(),
            ),
            partition,
            &symbols,
        )
        .unwrap();
        let members = (cold.readmission.capture_members)(
            fixture_lane,
            execution,
            partition,
            &commitment,
            cold.schema.as_ref(),
            cold.schema_carrier_digest,
        )
        .unwrap();
        let source = Arc::new(CountedSource {
            history: members.history.0,
            members: [members.head.summary.clone(), members.history.clone()]
                .into_iter()
                .chain(members.head.pages.iter().cloned())
                .collect(),
            reads: AtomicUsize::new(0),
            history_reads: AtomicUsize::new(0),
            corrupt: AtomicBool::new(false),
        });
        (
            RelationalColdRegion {
                directory: members
                    .directory
                    .descriptor(
                        fixture_lane,
                        &worth_execution::ExecutionRequest::serial(
                            &worth_harness::facade::execution_fixture::serial_request(),
                        ),
                    )
                    .unwrap(),
                history_members: members.history_members,
                head: members.head.summary.0,
                head_pages: std::sync::Arc::new(members.head.roster.clone()),
                history: members.history.0,
                kind_authority: members.kind_authority,
                live_counts: super::LiveRecordCounts::from_partition(partition),
                content_digest: commitment.digest(partition.partition_id),
                source: Some(source.clone()),
                ..cold.clone()
            },
            source,
        )
    })
}

fn assert_content(
    head: &PartitionState,
    full: &PartitionState,
    symbols: &worth_relational_contracts::internal_port::symbols::data::string_interner::StringInterner,
    incremental: &PartitionContentCommitment,
) {
    worth_relational_branch::internal_port::branch::root::capture::with_reconstruction_fixture_for_test(|fixture_lane| {
        let oracle = full.partition_content_digest_for_test(symbols).unwrap();
        assert_eq!(incremental.digest(head.partition_id), oracle);
        assert_eq!(
            PartitionContentCommitment::capture_layered(
                fixture_lane,
                &worth_execution::ExecutionRequest::serial(
                    &worth_harness::facade::execution_fixture::serial_request()
                ),
                head,
                symbols
            )
            .unwrap()
            .0
            .digest(head.partition_id),
            oracle
        );
    })
}
