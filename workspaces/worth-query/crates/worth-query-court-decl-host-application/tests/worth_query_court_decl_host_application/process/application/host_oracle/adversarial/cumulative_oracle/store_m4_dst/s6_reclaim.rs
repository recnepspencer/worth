//! Scenario S6: end-to-end safe reclamation with genuinely COLD `retain_members`
//! cells (NOT warmed before reclaim!), `RootProtectionRegistry` readers, sibling
//! branches, durable pins + active `PhysicalRootPinLoan` guards held ACROSS every
//! reclaim pass, strict `Drained` completion, and measurable returned disk bytes.
use super::phys_ops;
use super::BackendKind;
use crate::process::application::historical_cursors::{
    make_rows, test_budget, test_origin, test_query, test_schema,
};
use worth_execution::ExecutionRequest;
use worth_foundational::facade::{HomeIdentity, HomeIncarnation};
use worth_query_testkit_application_oracle::facade::{home_opening, world_home};
use worth_relational::facade::config::ResidencyBudget;
use worth_relational::facade::history::{BranchId, CommitId};
use worth_relational::facade::identity::PartitionId;
use worth_relational::facade::transactions::{CreateIntent, MutationIntent};
use worth_runtime_world::facade::{
    HistoricalBasisRetentionKind, HistoricalReadDenial, LeaseState, NestedDropPolicy, PinScope,
    PinSpec, RuntimeWorldRetentionPort,
};
use worth_store::physical_runtime::{
    PhysicalReclaimBudget, PhysicalReclaimPassEnd, PhysicalRetirementDenial,
};
use worth_store::pin_table::{RootPinDropPolicy, RootPinId, RootPinState, VolatileRootPinTable};
use worth_store_application::{HistoricalChunkGeometry, MemoryHistoricalBasisStore};

fn open_s6_budgeted_world(
    loc: &std::path::Path,
    init: bool,
    exec: &ExecutionRequest<'_, '_>,
) -> world_home::WorldHomeFixture {
    let builder = crate::workload::runtime_builder(crate::schema_transition::SOURCE)
        .residency_budget(ResidencyBudget {
            head_working_set_bytes: 256 * 1024,
            historical_working_set_bytes: 128 * 1024,
            max_in_flight_fill_bytes: 64 * 1024,
            streaming_window_bytes: 16 * 1024,
        });
    let fx = world_home::open(home_opening::request(loc, builder), exec).unwrap();
    if init {
        drop(fx.bootstrap_root(exec));
    }
    fx
}

pub(super) fn run_s6_safe_reclamation_and_space_return(backend: BackendKind, seed: u64) {
    let req = crate::workload::serial_request();
    let exec = ExecutionRequest::serial(&req);
    let main = BranchId("main".into());
    let sib = BranchId(format!("s6-sib-{seed}"));

    match backend {
        BackendKind::Memory => {
            let pins = VolatileRootPinTable::default();
            let p1 = pins
                .pin(
                    10,
                    None,
                    RootPinDropPolicy::RetainUntilChildrenDrain,
                    b"s6-root".to_vec(),
                )
                .unwrap();
            let _loan = pins.loan(p1).unwrap();
            assert!(pins.protects_root(10));
            assert!(!pins.protects_root(11), "unrelated root 11 is reclaimable");
            assert_eq!(pins.expire(p1).unwrap(), RootPinState::Expiring);
            assert!(pins.protects_root(10));
            pins.release_loan(p1);
            assert_eq!(pins.state(p1), Some(RootPinState::Expired));
            assert!(!pins.protects_root(10));

            let budget = test_budget(64 * 1024, 64 * 1024);
            let mem = MemoryHistoricalBasisStore::new(
                HomeIdentity::from_observed_bytes([0x66; 16]).unwrap(),
                HomeIncarnation::initial(),
                budget,
            );
            let schema = test_schema(1, 0x61);
            let query = test_query(&schema);
            let origin = test_origin("main", 0x62);
            let rows = make_rows(8, "s6-mem", 2, 32);
            let (comm, _) = mem
                .retain_basis(
                    CommitId(601),
                    origin,
                    schema.clone(),
                    HistoricalBasisRetentionKind::PinLease,
                    rows,
                    HistoricalChunkGeometry::default(),
                )
                .unwrap();
            assert!(mem
                .open_historical_cursor(&exec, CommitId(601), comm, query.clone(), &schema)
                .is_ok());
            mem.prune_basis(CommitId(601)).unwrap();
            assert_eq!(
                mem.open_historical_cursor(&exec, CommitId(601), comm, query, &schema)
                    .err(),
                Some(HistoricalReadDenial::HistoryUnavailable {
                    commit_id: CommitId(601)
                })
            );
        }
        BackendKind::Directory => {
            let dir = tempfile::tempdir().unwrap();
            let loc = dir.path().join("home");
            let (base_ent, expected_initial);
            // Session 1: commit data across 4 partitions under a ResidencyBudget, capture
            // ground-truth `expected_initial`, and checkpoint so Session 2 reopens with
            // genuinely COLD `retain_members` cells!
            {
                let fx = open_s6_budgeted_world(&loc, true, &exec);
                let rt = fx.home.relational().runtime();
                let mut picked = None;
                for p in 1..=4u32 {
                    let mut batch = crate::batches::create(p as usize);
                    if let MutationIntent::Create(CreateIntent::Entity(spec)) =
                        &mut batch.intents[0]
                    {
                        spec.partition_id = PartitionId(p);
                    }
                    let c = crate::workload::commit(rt, &exec, &main, batch).unwrap();
                    if p == 3 {
                        picked = Some(c.changed_records[0].clone());
                    }
                    rt.snapshots().release_snapshot(&c.snapshot).unwrap();
                }
                base_ent = picked.expect("partition 3 entity");
                expected_initial = crate::workload::states_of(rt, &[base_ent.clone()]);
                let (_, src) = rt.observe_fork_source(&main).unwrap();
                rt.fork_branch(&exec, sib.clone(), src).unwrap();
                fx.home.checkpoint(&exec).unwrap();
                crate::durable_run::world::close(fx, &exec);
            }

            // Session 2: cold reopen — DO NOT read `base_ent` before reclaim!
            let fx = open_s6_budgeted_world(&loc, false, &exec);
            let rt = fx.home.relational().runtime();
            let reads_at_reopen = fx.home.relational().cold_storage_reads().member_reads;
            assert!(
                reads_at_reopen <= 2,
                "S6 Directory: retain_members cell must remain genuinely cold before reclaim (member_reads={reads_at_reopen})"
            );

            crate::media_case::with_world_serving(&fx, |serving| {
                let written =
                    phys_ops::append_physical_record(serving, [0x60; 32], b"s6-held-bytes");
                let held_rec = written.into_acknowledgment().record_ids().next().unwrap();
                let reader_hold = serving.records().unwrap();
                phys_ops::rewrite_inline_segment(serving, [0x61; 32]);

                let retention = fx.home.frontier_retention();
                let frontier_pin = retention
                    .capture_and_pin_frontier(PinSpec {
                        scope: PinScope::new(6),
                        parent_pin: None,
                        nested_drop_policy: NestedDropPolicy::RetainUntilChildrenDrain,
                    })
                    .unwrap();
                let pin_raw = RootPinId::from_ordinal(frontier_pin.pin_id().ordinal());
                // Hold the active `PhysicalRootPinLoan` ACROSS every reclaim pass!
                let active_pin_loan = serving.root_pins().unwrap().loan(pin_raw).unwrap();
                let reader_two = serving.records().unwrap();

                let one = PhysicalReclaimBudget::new(1, u64::MAX);
                let mut unrelated_retired = 0u64;
                let mut unrelated_bytes = 0u64;
                for step in 0..6u8 {
                    phys_ops::rewrite_inline_segment(serving, [0x62 + step; 32]);
                    let pass = serving.reclaim_within_budget(one);
                    assert!(pass.retired_artifacts <= 1);
                    unrelated_retired += pass.retired_artifacts;
                    unrelated_bytes += pass.retired_bytes;
                    assert_eq!(
                        phys_ops::read_from_reader(&reader_hold, held_rec),
                        b"s6-held-bytes"
                    );
                    assert_eq!(
                        phys_ops::read_from_reader(&active_pin_loan.records().unwrap(), held_rec),
                        b"s6-held-bytes"
                    );
                    assert!(rt.branch_identity(&sib).is_ok());
                }
                assert!(
                    unrelated_retired >= 4 && unrelated_bytes > 0,
                    "S6: unrelated segments must reclaim while pin loan & readers live: retired={unrelated_retired}, bytes={unrelated_bytes}"
                );
                // Even if lease begins expiring while `active_pin_loan` is held across reclaim,
                // the loan keeps the root protected in `Expiring` until dropped!
                let pin_id = frontier_pin.pin_id();
                assert_eq!(
                    retention.expire_lease(pin_id).unwrap().state(),
                    LeaseState::Expiring
                );
                let mut hit_protected = false;
                for _ in 0..16 {
                    let p = serving.reclaim_within_budget(PhysicalReclaimBudget::new(8, u64::MAX));
                    if p.end == PhysicalReclaimPassEnd::Denied(PhysicalRetirementDenial::Protected)
                    {
                        hit_protected = true;
                        break;
                    }
                }
                assert!(
                    hit_protected,
                    "S6: held active_pin_loan + reader_hold must block reclamation with Denied(Protected)"
                );
                assert_eq!(
                    phys_ops::read_from_reader(&active_pin_loan.records().unwrap(), held_rec),
                    b"s6-held-bytes"
                );
                // Confirm `retain_members` cell is STILL cold prior to dropping holders!
                assert_eq!(
                    fx.home.relational().cold_storage_reads().member_reads,
                    reads_at_reopen,
                    "S6: retain_members cell must remain cold across all protected reclaim passes"
                );

                // Drop EVERY holder + settle pin -> measure space return BEFORE warming `base_ent`!
                drop(active_pin_loan);
                drop(reader_hold);
                drop(reader_two);
                drop(frontier_pin);
                let _ = retention.settle_drained().unwrap();
                assert_eq!(retention.lease_state(pin_id), Some(LeaseState::Expired));
                drop(retention);

                let (seg_bytes_before, seg_count_before) = phys_ops::segment_bytes_and_count(&loc);
                assert!(seg_bytes_before > 0);

                let mut total_retired = 0u64;
                let mut total_bytes = 0u64;
                let mut drained = false;
                for _ in 0..64 {
                    let pass = serving.reclaim_within_budget(one);
                    total_retired += pass.retired_artifacts;
                    total_bytes += pass.retired_bytes;
                    match pass.end {
                        PhysicalReclaimPassEnd::Drained => {
                            drained = true;
                            break;
                        }
                        PhysicalReclaimPassEnd::BudgetExhausted => continue,
                        PhysicalReclaimPassEnd::Denied(denial) => {
                            panic!(
                                "S6 drain MUST NOT end Denied after holders released: {denial:?}"
                            );
                        }
                    }
                }
                assert!(drained, "S6 reclamation must converge strictly to Drained");
                assert!(total_retired >= 2 && total_bytes > 0);
                let (seg_bytes_after, seg_count_after) = phys_ops::segment_bytes_and_count(&loc);
                assert!(
                    seg_count_after < seg_count_before && seg_bytes_after < seg_bytes_before,
                    "S6 must shrink on-disk segment bytes: before=({seg_count_before},{seg_bytes_before}) after=({seg_count_after},{seg_bytes_after})"
                );
                assert_eq!(
                    phys_ops::read_physical_record(serving, held_rec),
                    b"s6-held-bytes"
                );
                // NOW warm the cold `retain_members` cell AFTER all reclamation finished!
                assert_eq!(
                    fx.home.relational().cold_storage_reads().member_reads,
                    reads_at_reopen,
                    "S6: base_ent cell must stay cold across full reclaim drain"
                );
            });
            let reads_before_warm = fx.home.relational().cold_storage_reads().member_reads;
            assert_eq!(
                crate::workload::states_of(rt, &[base_ent.clone()]),
                expected_initial
            );
            assert!(
                fx.home.relational().cold_storage_reads().member_reads > reads_before_warm,
                "S6: base_ent cell must have stayed cold during reclaim and warmed cleanly after"
            );
            let sib_id = rt.branch_identity(&sib).unwrap();
            rt.owner_component_services()
                .lifecycle_port()
                .delete_branch(&exec, &sib_id)
                .unwrap();
            fx.home.checkpoint(&exec).unwrap();
            crate::durable_run::world::close(fx, &exec);
        }
    }
}
