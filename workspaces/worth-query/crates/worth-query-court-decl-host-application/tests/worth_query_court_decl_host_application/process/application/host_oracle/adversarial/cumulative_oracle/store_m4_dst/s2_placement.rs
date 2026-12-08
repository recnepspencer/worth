//! Scenario S2: oversized single placement group (`historical_evictions > 0`),
//! oversized single-record version history (`> budget`, `continuation_pages_faulted > 0`),
//! oversized single-vertex hub adjacency directly on the hub entity's own Relational
//! `REG8` adjacency continuation pages (`> tight budget`, bounded via continuation paging),
//! exact logical slot reuse, and exact 1-to-1 persisted pending reservation continuity
//! (`CHK24`) across paged reopen (`G7`).
use super::s2_hub_helpers::{
    assert_hub_continuation_traversal, build_hub_fanout, build_oversized_single_record_rows,
    prepare_in_partition,
};
use super::BackendKind;
use crate::process::application::historical_cursors::{
    drain_cursor, test_origin, test_query, test_schema,
};
use worth_execution::ExecutionRequest;
use worth_foundational::facade::{HomeIdentity, HomeIncarnation};
use worth_query_testkit_application_oracle::facade::{home_opening, world_home};
use worth_relational::facade::config::{RelationalRuntimeProfile, ResidencyBudget};
use worth_relational::facade::history::{BranchId, CommitId};
use worth_relational::facade::identity::{EntityId, PartitionId};
use worth_relational::facade::mvcc::RelationalPublicationOutcome;
use worth_relational::facade::transactions::{
    CreateIntent, MutationIntent, RecordRef, WorkerIntentBatch,
};
use worth_runtime_world::facade::HistoricalBasisRetentionKind;
use worth_store_application::{HistoricalChunkGeometry, MemoryHistoricalBasisStore};

pub(super) fn open_world_budgeted(
    loc: &std::path::Path,
    budget: ResidencyBudget,
    init_world: bool,
    exec: &ExecutionRequest<'_, '_>,
) -> world_home::WorldHomeFixture {
    let builder =
        crate::workload::runtime_builder(crate::schema_transition::SOURCE).residency_budget(budget);
    let fixture = world_home::open(home_opening::request(loc, builder), exec).unwrap();
    if init_world {
        drop(fixture.bootstrap_root(exec));
    }
    fixture
}

pub(super) fn create_in_partition(step: usize, partition: u32, pad: usize) -> WorkerIntentBatch {
    let mut b = crate::batches::create(step);
    let MutationIntent::Create(CreateIntent::Entity(spec)) = &mut b.intents[0] else {
        panic!("entity create");
    };
    spec.partition_id = PartitionId(partition);
    if pad > 0 {
        let v = format!("p{partition}-{step}-{}", "v".repeat(pad));
        spec.fields = crate::batches::field_patch("name", &v);
    }
    b
}

pub(super) fn run_s2_single_group_fanout_and_paged_reopen(backend: BackendKind, seed: u64) {
    let req = crate::workload::serial_request();
    let exec = ExecutionRequest::serial(&req);
    let main = BranchId("main".into());
    let schema = test_schema(1, 0x20 ^ (seed as u8));
    let query = test_query(&schema);
    let origin = test_origin("main", 0x21);
    let hist_budget = ResidencyBudget {
        head_working_set_bytes: 256 * 1024,
        historical_working_set_bytes: 12 * 1024,
        max_in_flight_fill_bytes: 12 * 1024,
        streaming_window_bytes: 24 * 1024,
    };
    let geom = HistoricalChunkGeometry {
        rows_per_chunk: 4,
        inline_history_limit: 2,
        continuation_page_versions: 4,
        layered_initial: true,
    };
    let rows = build_oversized_single_record_rows(seed, hist_budget.historical_working_set_bytes);
    let cid = CommitId(2000 + (seed % 100));

    match backend {
        BackendKind::Memory => {
            let store = MemoryHistoricalBasisStore::new(
                HomeIdentity::from_observed_bytes([0x22; 16]).unwrap(),
                HomeIncarnation::initial(),
                hist_budget,
            );
            let (comm, _) = store
                .retain_basis(
                    cid,
                    origin,
                    schema.clone(),
                    HistoricalBasisRetentionKind::PinLease,
                    rows.clone(),
                    geom,
                )
                .unwrap();
            let mut cur = store
                .open_historical_cursor(&exec, cid, comm, query, &schema)
                .unwrap();
            assert_eq!(drain_cursor(&mut cur, &exec, 1), rows);
            drop(cur);
            let snap = store.residency_snapshot();
            assert!(snap.continuation_pages_faulted > 0 && snap.historical_evictions > 0);
            assert!(snap.historical_resident_bytes <= hist_budget.historical_working_set_bytes);
            assert_eq!(snap.historical_borrowed_bytes, 0);

            let rt = crate::workload::runtime_builder(crate::schema_transition::SOURCE)
                .profile(RelationalRuntimeProfile::AiWorkflow)
                .residency_budget(hist_budget)
                .build()
                .unwrap();
            let (hub, leaves, expected_rels) = build_hub_fanout(&rt, &exec, &main);
            assert_hub_continuation_traversal(&rt, &main, hub, &expected_rels, false);

            let drop_target = leaves[0];
            let del =
                crate::workload::commit(&rt, &exec, &main, crate::batches::delete(drop_target))
                    .unwrap();
            rt.snapshots().release_snapshot(&del.snapshot).unwrap();
            assert!(rt.retention().run_pass(&exec).unwrap().entity_reclaimable >= 1);
            let reused = crate::workload::commit(
                &rt,
                &exec,
                &main,
                create_in_partition(9999, drop_target.partition_id.0, 0),
            )
            .unwrap();
            let RecordRef::Entity(reused_ent) = reused.changed_records[0] else {
                panic!("reused")
            };
            rt.snapshots().release_snapshot(&reused.snapshot).unwrap();
            assert_eq!(reused_ent.local_slot, drop_target.local_slot);
            assert_eq!(reused_ent.generation.0, drop_target.generation.0 + 1);
        }
        BackendKind::Directory => {
            let dir = tempfile::tempdir().unwrap();
            let loc = dir.path().join("home");
            let reopen_budget = ResidencyBudget {
                head_working_set_bytes: 32 * 1024 * 1024,
                historical_working_set_bytes: 32 * 1024 * 1024,
                max_in_flight_fill_bytes: 32 * 1024 * 1024,
                streaming_window_bytes: 16 * 1024,
            };
            let (hub_id, expected_rels, deleted_ent, p2_reclaimed, expected_pending, s_a2);
            {
                let builder = crate::workload::runtime_builder(crate::schema_transition::SOURCE)
                    .profile(RelationalRuntimeProfile::AiWorkflow)
                    .residency_budget(reopen_budget);
                let fx = world_home::open(home_opening::request(&loc, builder), &exec).unwrap();
                drop(fx.bootstrap_root(&exec));
                let store = fx.home.historical_basis_store(hist_budget).unwrap();
                let (comm, _) = store
                    .retain_basis(
                        cid,
                        origin,
                        schema.clone(),
                        HistoricalBasisRetentionKind::PinLease,
                        rows.clone(),
                        geom,
                    )
                    .unwrap();
                let mut cur = store
                    .open_historical_cursor(&exec, cid, comm, query, &schema)
                    .unwrap();
                assert_eq!(drain_cursor(&mut cur, &exec, 1), rows);
                drop(cur);
                let snap = store.residency_snapshot();
                assert!(snap.continuation_pages_faulted > 0 && snap.historical_evictions > 0);
                assert!(
                    snap.historical_resident_bytes <= hist_budget.historical_working_set_bytes
                        && snap.historical_borrowed_bytes == 0
                );
                drop(store);

                let rt = fx.home.relational().runtime();
                let (hub, _, rels) = build_hub_fanout(rt, &exec, &main);
                (hub_id, expected_rels) = (hub, rels);
                let extra =
                    crate::workload::commit(rt, &exec, &main, crate::batches::create(900)).unwrap();
                let RecordRef::Entity(drop_ent) = extra.changed_records[0] else {
                    panic!("ent")
                };
                deleted_ent = drop_ent;
                rt.snapshots().release_snapshot(&extra.snapshot).unwrap();
                let del =
                    crate::workload::commit(rt, &exec, &main, crate::batches::delete(drop_ent))
                        .unwrap();
                rt.snapshots().release_snapshot(&del.snapshot).unwrap();

                let p2_seed =
                    crate::workload::commit(rt, &exec, &main, create_in_partition(910, 2, 0))
                        .unwrap();
                let RecordRef::Entity(p2_ent) = p2_seed.changed_records[0] else {
                    panic!("p2")
                };
                p2_reclaimed = p2_ent;
                rt.snapshots().release_snapshot(&p2_seed.snapshot).unwrap();
                let p2_del =
                    crate::workload::commit(rt, &exec, &main, crate::batches::delete(p2_ent))
                        .unwrap();
                rt.snapshots().release_snapshot(&p2_del.snapshot).unwrap();
                assert!(rt.retention().run_pass(&exec).unwrap().entity_reclaimable >= 2);

                let (prep_reclaim, b0) = prepare_in_partition(rt, &exec, 950, 2);
                let (prep_tail1, b1) = prepare_in_partition(rt, &exec, 951, 2);
                let (prep_tail2, b2) = prepare_in_partition(rt, &exec, 952, 2);
                expected_pending = rt.certification_pending_reservations();
                assert_eq!(expected_pending.len(), 3);
                assert_eq!(
                    expected_pending[0],
                    (
                        0,
                        2,
                        p2_reclaimed.local_slot.0,
                        p2_reclaimed.generation.0 + 1,
                        true
                    )
                );
                let s_a1 = expected_pending[1].2;
                s_a2 = expected_pending[2].2;
                assert_eq!(
                    (expected_pending[1].3, expected_pending[2].3, s_a2),
                    (1, 1, s_a1 + 1)
                );

                fx.home.checkpoint(&exec).unwrap();
                drop((prep_reclaim, prep_tail1, prep_tail2, b0, b1, b2));
                drop(fx);
            }

            let reopened_builder =
                crate::workload::runtime_builder(crate::schema_transition::SOURCE)
                    .profile(RelationalRuntimeProfile::AiWorkflow)
                    .residency_budget(reopen_budget);
            let reopened =
                world_home::open(home_opening::request(&loc, reopened_builder), &exec).unwrap();
            let reads = reopened.home.relational().cold_storage_reads();
            assert!(
                reads.member_reads <= 2 && reads.commit_reads < 12,
                "G7: {reads:?}"
            );
            let rt = reopened.home.relational().runtime();
            assert_eq!(rt.certification_paged_pending_reservation_count(), 3);

            // Real cold hub adjacency continuation traversal directly on hub's REG8 pages!
            assert_hub_continuation_traversal(rt, &main, hub_id, &expected_rels, true);

            // Exact 1-to-1 pre-reopen vs post-reopen persisted CHK24 reservation continuity!
            assert_eq!(
                rt.certification_persisted_chk24_pending_reservations(),
                expected_pending
            );

            // Exact main-partition slot reuse across reopen.
            let reused =
                crate::workload::commit(rt, &exec, &main, crate::batches::create(999)).unwrap();
            let RecordRef::Entity(reused_ent) = reused.changed_records[0] else {
                panic!("reused")
            };
            rt.snapshots().release_snapshot(&reused.snapshot).unwrap();
            assert_eq!(reused_ent.local_slot, deleted_ent.local_slot);
            assert_eq!(reused_ent.generation.0, deleted_ent.generation.0 + 1);

            // Exact Partition 2 post-reopen continuity: abandoned reclaimed slot frees exact
            // slot at `gen + 2`; next append lands at exact `s_a2 + 1, gen = 1`!
            let alloc1 =
                crate::workload::commit(rt, &exec, &main, create_in_partition(1001, 2, 0)).unwrap();
            let RecordRef::Entity(a1_ent) = alloc1.changed_records[0] else {
                panic!("a1")
            };
            rt.snapshots().release_snapshot(&alloc1.snapshot).unwrap();
            assert_eq!(
                a1_ent,
                EntityId::new(
                    PartitionId(2),
                    p2_reclaimed.local_slot.0,
                    p2_reclaimed.generation.0 + 2
                )
            );
            let alloc2 =
                crate::workload::commit(rt, &exec, &main, create_in_partition(1002, 2, 0)).unwrap();
            let RecordRef::Entity(a2_ent) = alloc2.changed_records[0] else {
                panic!("a2")
            };
            rt.snapshots().release_snapshot(&alloc2.snapshot).unwrap();
            assert_eq!(a2_ent, EntityId::new(PartitionId(2), s_a2 + 1, 1));

            // Post-reopen exact cancel -> exact slot reuse -> commit lands at exact reserved identity!
            let del_a1 =
                crate::workload::commit(rt, &exec, &main, crate::batches::delete(a1_ent)).unwrap();
            rt.snapshots().release_snapshot(&del_a1.snapshot).unwrap();
            assert!(rt.retention().run_pass(&exec).unwrap().entity_reclaimable >= 1);
            let (cand_cancel, bc) = prepare_in_partition(rt, &exec, 1003, 2);
            let expected_cancel = (0, 2, a1_ent.local_slot.0, a1_ent.generation.0 + 1, true);
            assert_eq!(
                rt.certification_pending_reservations(),
                vec![expected_cancel]
            );
            rt.preparation_port()
                .discard_prepared_candidate(cand_cancel)
                .unwrap();
            drop(bc);
            assert!(rt.certification_pending_reservations().is_empty());

            let (cand_commit, bcm) = prepare_in_partition(rt, &exec, 1004, 2);
            let expected_commit = (0, 2, a1_ent.local_slot.0, a1_ent.generation.0 + 2, true);
            assert_eq!(
                rt.certification_pending_reservations(),
                vec![expected_commit]
            );
            let RelationalPublicationOutcome::Performed(perf_c) = rt
                .publication_port()
                .compare_and_publish(&exec, cand_commit)
            else {
                panic!("reserved commit must publish");
            };
            let done_c = rt.settle_performed_publication(perf_c).unwrap();
            let RecordRef::Entity(committed_c) = done_c.changed_records[0] else {
                panic!("committed_c")
            };
            assert_eq!(
                committed_c,
                EntityId::new(PartitionId(2), a1_ent.local_slot.0, a1_ent.generation.0 + 2)
            );
            rt.snapshots().release_snapshot(&done_c.snapshot).unwrap();
            drop(bcm);
            assert!(rt.certification_pending_reservations().is_empty());
            crate::durable_run::world::close(reopened, &exec);
        }
    }
}
