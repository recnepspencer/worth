//! Scenario S1: real-allocation working-set eviction exceeding configured
//! `ResidencyBudget`, cleared `raw_head`/`raw_full` caches, AB/BA deadlock
//! freedom with coordinated concurrent reader+writer threads, and basis-safe
//! cold <-> warm rewarm parity on BOTH Memory and Directory backends.
use super::{BackendKind, SplitMix64};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use worth_execution::ExecutionRequest;
use worth_query_testkit_application_oracle::facade::{home_opening, world_home};
use worth_relational::facade::config::ResidencyBudget;
use worth_relational::facade::history::BranchId;
use worth_relational::facade::identity::PartitionId;
use worth_relational::facade::mvcc::RelationalTransactionIntent;
use worth_relational::facade::transactions::{
    CreateIntent, MutationIntent, RecordRef, WorkerIntentBatch,
};

fn create_large_in_partition(step: usize, partition: u32, payload_len: usize) -> WorkerIntentBatch {
    let mut batch = crate::batches::create(step);
    let MutationIntent::Create(CreateIntent::Entity(spec)) = &mut batch.intents[0] else {
        panic!("expected entity create");
    };
    spec.partition_id = PartitionId(partition);
    let big = format!("s1-p{partition}-k{step}-{}", "x".repeat(payload_len));
    spec.fields = crate::batches::field_patch("name", &big);
    batch
}

fn read_records_one_by_one(
    rt: &worth_relational::facade::runtime::RelationalRuntime,
    exec: &ExecutionRequest<'_, '_>,
    records: &[RecordRef],
) -> Vec<String> {
    let (_, basis) = rt.observe_branch(&rt.main_branch_identity()).unwrap();
    records
        .iter()
        .map(|rec| {
            let mut tx = rt
                .begin_branch_transaction(&basis, RelationalTransactionIntent::ordinary())
                .unwrap();
            match rec {
                RecordRef::Entity(e) => {
                    format!("{:?}", tx.read_entity(exec, *e).unwrap().effective())
                }
                RecordRef::Relation(r) => {
                    format!("{:?}", tx.read_relation(exec, *r).unwrap().effective())
                }
            }
        })
        .collect()
}

fn open_world_with_budget(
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

/// S1: Real eviction pressure exceeding configured `ResidencyBudget`, measurable
/// resident drop & `raw_head`/`raw_full` cache release, zero AB/BA deadlock across
/// coordinated concurrent reader+writer threads, and cold <-> warm parity.
pub(super) fn run_s1_eviction_and_rewarm(backend: BackendKind, seed: u64) {
    let mut rng = SplitMix64::new(seed ^ 0x5100_0001);
    let req = crate::workload::serial_request();
    let exec = ExecutionRequest::serial(&req);
    let main = BranchId("main".into());
    // 14 distinct partitions * ~10 KB resident each > 48 KB Head budget -> forces real evictions!
    let partitions = 14u32;
    let payload_len = 2048usize;
    let tight_budget = ResidencyBudget {
        head_working_set_bytes: 48 * 1024,
        historical_working_set_bytes: 32 * 1024,
        max_in_flight_fill_bytes: 64 * 1024,
        streaming_window_bytes: 16 * 1024,
    };

    // Canonical MemoryOnly reference for exact cold <-> warm parity.
    let reference = crate::workload::runtime_builder(crate::schema_transition::SOURCE)
        .residency_budget(ResidencyBudget {
            head_working_set_bytes: 2 * 1024 * 1024,
            historical_working_set_bytes: 2 * 1024 * 1024,
            max_in_flight_fill_bytes: 512 * 1024,
            streaming_window_bytes: 16 * 1024,
        })
        .build()
        .unwrap();
    let mut records = Vec::new();
    for p in 1..=partitions {
        let mut batch = WorkerIntentBatch::new(format!("s1-fill-{p}"));
        for k in 0..2 {
            batch
                .intents
                .extend(create_large_in_partition((p as usize) * 10 + k, p, payload_len).intents);
        }
        let out = crate::workload::commit(&reference, &exec, &main, batch).unwrap();
        records.extend(out.changed_records.iter().cloned());
        reference
            .snapshots()
            .release_snapshot(&out.snapshot)
            .unwrap();
    }
    let expected_initial = read_records_one_by_one(&reference, &exec, &records);

    struct StopGuard<'a>(&'a AtomicBool);
    impl Drop for StopGuard<'_> {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Release);
        }
    }

    match backend {
        BackendKind::Memory => {
            // Budgeted Memory runtime + HistoricalWorkingSetPool eviction exceeding budget.
            let mem_rt = crate::workload::runtime_builder(crate::schema_transition::SOURCE)
                .residency_budget(tight_budget)
                .build()
                .unwrap();
            let mut mem_records = Vec::new();
            for p in 1..=partitions {
                let mut batch = WorkerIntentBatch::new(format!("s1-mem-{p}"));
                for k in 0..2 {
                    let b = create_large_in_partition((p as usize) * 10 + k, p, payload_len);
                    batch.intents.extend(b.intents);
                }
                let out = crate::workload::commit(&mem_rt, &exec, &main, batch).unwrap();
                mem_records.extend(out.changed_records.iter().cloned());
                mem_rt.snapshots().release_snapshot(&out.snapshot).unwrap();
            }
            assert_eq!(
                read_records_one_by_one(&mem_rt, &exec, &mem_records),
                expected_initial
            );

            // Real Memory eviction pressure exceeding tight historical budget!
            let hist_store = worth_store_application::MemoryHistoricalBasisStore::new(
                worth_foundational::facade::HomeIdentity::from_observed_bytes([0x51; 16]).unwrap(),
                worth_foundational::facade::HomeIncarnation::initial(),
                ResidencyBudget {
                    head_working_set_bytes: 32 * 1024,
                    historical_working_set_bytes: 8 * 1024,
                    max_in_flight_fill_bytes: 8 * 1024,
                    streaming_window_bytes: 4 * 1024,
                },
            );
            let schema = crate::process::application::historical_cursors::test_schema(1, 0x51);
            let query = crate::process::application::historical_cursors::test_query(&schema);
            let origin = crate::process::application::historical_cursors::test_origin("main", 0x51);
            let rows = crate::process::application::historical_cursors::make_rows(
                24,
                &format!("s1-mem-evict-{seed}"),
                4,
                256,
            );
            let cid = worth_relational::facade::history::CommitId(101);
            let (comm, _) = hist_store
                .retain_basis(
                    cid,
                    origin,
                    schema.clone(),
                    worth_runtime_world::facade::HistoricalBasisRetentionKind::PinLease,
                    rows.clone(),
                    worth_store_application::HistoricalChunkGeometry {
                        rows_per_chunk: 4,
                        inline_history_limit: 2,
                        continuation_page_versions: 2,
                        layered_initial: true,
                    },
                )
                .unwrap();
            let mut cur = hist_store
                .open_historical_cursor(&exec, cid, comm, query, &schema)
                .unwrap();
            let drained =
                crate::process::application::historical_cursors::drain_cursor(&mut cur, &exec, 4);
            drop(cur);
            assert_eq!(drained, rows);
            let hsnap = hist_store.residency_snapshot();
            assert!(
                hsnap.historical_evictions > 0,
                "S1 Memory must trigger real evictions exceeding budget: {hsnap:?}"
            );
            assert!(hsnap.historical_resident_bytes <= 8 * 1024);
            assert_eq!(hsnap.historical_borrowed_bytes, 0);

            // Coordinated concurrent reader+writer threads without AB/BA deadlock.
            let (_, open_basis) = mem_rt
                .observe_branch(&mem_rt.main_branch_identity())
                .unwrap();
            let stop = AtomicBool::new(false);
            let reads_done = AtomicUsize::new(0);
            let edits = AtomicUsize::new(0);
            let chosen = match mem_records[rng.range(mem_records.len())] {
                RecordRef::Entity(e) => e,
                _ => unreachable!(),
            };
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    let _stop_guard = StopGuard(&stop);
                    let r = crate::workload::serial_request();
                    let ex = ExecutionRequest::serial(&r);
                    for _ in 0..50 {
                        if reads_done.load(Ordering::Acquire) > 0 {
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(1));
                    }
                    for i in 0..4 {
                        let out = crate::workload::commit(
                            &mem_rt,
                            &ex,
                            &main,
                            crate::batches::update(chosen, 1000 + i),
                        )
                        .unwrap();
                        mem_rt.snapshots().release_snapshot(&out.snapshot).unwrap();
                        edits.fetch_add(1, Ordering::AcqRel);
                    }
                });
                while !stop.load(Ordering::Acquire) {
                    let view = mem_rt
                        .read_truth()
                        .read_observation(&exec, &open_basis.observation())
                        .unwrap()
                        .unwrap();
                    assert_eq!(view.entities().len(), (partitions as usize) * 2);
                    reads_done.fetch_add(1, Ordering::AcqRel);
                    std::thread::yield_now();
                }
            });
            assert_eq!(edits.load(Ordering::Acquire), 4);
            assert!(reads_done.load(Ordering::Acquire) > 0);
            drop(open_basis);
            let p2 = mem_rt.inspect_what_happened().residency_pressure().unwrap();
            assert_eq!(p2.head_borrowed_bytes, 0);
            assert_eq!(p2.raw_load_cache_bytes, 0);
        }
        BackendKind::Directory => {
            let dir = tempfile::tempdir().unwrap();
            let loc = dir.path().join("home");
            let mut dir_records = Vec::new();
            {
                let fx = open_world_with_budget(&loc, tight_budget, true, &exec);
                let rt = fx.home.relational().runtime();
                for p in 1..=partitions {
                    let mut batch = WorkerIntentBatch::new(format!("s1-dir-{p}"));
                    for k in 0..2 {
                        let b = create_large_in_partition((p as usize) * 10 + k, p, payload_len);
                        batch.intents.extend(b.intents);
                    }
                    let out = crate::workload::commit(rt, &exec, &main, batch).unwrap();
                    dir_records.extend(out.changed_records.iter().cloned());
                    rt.snapshots().release_snapshot(&out.snapshot).unwrap();
                }
                fx.home.checkpoint(&exec).unwrap();
                crate::durable_run::world::close(fx, &exec);
            }
            // Reopen cold under the SAME tight ResidencyBudget -> force real eviction!
            let reopened = open_world_with_budget(&loc, tight_budget, false, &exec);
            let rt = reopened.home.relational().runtime();
            let initial_reads = reopened.home.relational().cold_storage_reads().member_reads;
            assert!(
                initial_reads <= 2,
                "Directory reopen must start cold (got {initial_reads})"
            );
            // Bounded scan across all 14 partitions (one short tx per record so borrows
            // drop between partitions) exceeds 32 KB Head budget -> triggers real eviction!
            let cold_states = read_records_one_by_one(rt, &exec, &dir_records);
            assert_eq!(cold_states, expected_initial);
            let after_scan_reads = reopened.home.relational().cold_storage_reads().member_reads;
            assert!(after_scan_reads > initial_reads);
            let p_evict = rt.inspect_what_happened().residency_pressure().unwrap();
            assert!(
                p_evict.evictions_completed > 0,
                "S1 Directory scan exceeding ResidencyBudget MUST evict: {p_evict:?}"
            );
            assert!(
                p_evict.head_resident_bytes <= tight_budget.head_working_set_bytes,
                "resident bytes must stay within budget after eviction: {p_evict:?}"
            );
            assert_eq!(p_evict.head_borrowed_bytes, 0);
            assert_eq!(
                p_evict.raw_load_cache_bytes, 0,
                "eviction must release raw_head/raw_full caches"
            );
            // Second scan must rewarm evicted cold partitions from storage (proving real drop!).
            assert_eq!(
                read_records_one_by_one(rt, &exec, &dir_records),
                expected_initial
            );
            assert!(
                reopened.home.relational().cold_storage_reads().member_reads > after_scan_reads,
                "rewarming evicted partitions must hit cold storage again"
            );

            // Coordinated concurrent reader + writer under eviction pressure -> zero AB/BA deadlock!
            let target_idx = rng.range(dir_records.len());
            let target = match dir_records[target_idx] {
                RecordRef::Entity(e) => e,
                _ => unreachable!(),
            };
            let stop = AtomicBool::new(false);
            let reader_passes = AtomicUsize::new(0);
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    let _stop_guard = StopGuard(&stop);
                    let r = crate::workload::serial_request();
                    let ex = ExecutionRequest::serial(&r);
                    for _ in 0..50 {
                        if reader_passes.load(Ordering::Acquire) > 0 {
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(1));
                    }
                    for step in 0..3 {
                        let mut attempt = 0;
                        let out = loop {
                            match crate::workload::commit(
                                rt,
                                &ex,
                                &main,
                                crate::batches::update(target, 2000 + step),
                            ) {
                                Ok(out) => break out,
                                Err(err) if attempt < 64 => {
                                    let msg = format!("{err:?}");
                                    assert!(
                                        msg.contains("MissingSymbolMaintenancePredecessor")
                                            || msg.contains("MemoryExhausted"),
                                        "unexpected concurrent commit error: {msg}"
                                    );
                                    attempt += 1;
                                    std::thread::sleep(std::time::Duration::from_millis(1));
                                }
                                Err(err) => panic!("concurrent commit exhausted retries: {err:?}"),
                            }
                        };
                        rt.snapshots().release_snapshot(&out.snapshot).unwrap();
                    }
                });
                let mut cursor = 0usize;
                while !stop.load(Ordering::Acquire) {
                    let RecordRef::Entity(ent) = dir_records[cursor % dir_records.len()] else {
                        unreachable!()
                    };
                    cursor += 1;
                    let (_, cur_basis) = rt.observe_branch(&rt.main_branch_identity()).unwrap();
                    if let Ok(mut tx) = rt.begin_branch_transaction(
                        &cur_basis,
                        worth_relational::facade::mvcc::RelationalTransactionIntent::ordinary(),
                    ) && let Ok(read) = tx.read_entity(&exec, ent)
                    {
                        assert!(read.effective().is_some());
                        reader_passes.fetch_add(1, Ordering::AcqRel);
                    }
                    std::thread::yield_now();
                }
            });
            assert!(
                reader_passes.load(Ordering::Acquire) > 0,
                "S1 Directory concurrent reader must observe >= 1 live pass before writer stops"
            );

            // Basis-safe post-update rewarm parity against MemoryOnly reference!
            let ref_target = match records[target_idx] {
                RecordRef::Entity(e) => e,
                _ => unreachable!(),
            };
            for step in 0..3 {
                let out = crate::workload::commit(
                    &reference,
                    &exec,
                    &main,
                    crate::batches::update(ref_target, 2000 + step),
                )
                .unwrap();
                reference
                    .snapshots()
                    .release_snapshot(&out.snapshot)
                    .unwrap();
            }
            assert_eq!(
                read_records_one_by_one(rt, &exec, &dir_records),
                read_records_one_by_one(&reference, &exec, &records)
            );
            let p_final = rt.inspect_what_happened().residency_pressure().unwrap();
            assert_eq!(p_final.head_borrowed_bytes, 0);
            assert_eq!(p_final.raw_load_cache_bytes, 0);
            crate::durable_run::world::close(reopened, &exec);
        }
    }
}
