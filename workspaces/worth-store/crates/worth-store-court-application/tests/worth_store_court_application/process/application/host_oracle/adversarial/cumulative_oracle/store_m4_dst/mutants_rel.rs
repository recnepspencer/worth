//! Real Relational `worth-relational-storage` negative-mutant witnesses for M1
//! (`raw_head`/`raw_full` cache clear on eviction) and M3 (`seal_region_chunks`
//! omitted adjacency edge before hashing + cold-vs-canonical summary verifier).
use super::s2_placement::{create_in_partition, open_world_budgeted};
use worth_execution::ExecutionRequest;
use worth_relational::facade::config::ResidencyBudget;
use worth_relational::facade::history::BranchId;
use worth_relational::facade::identity::{KindId, PartitionId};
use worth_relational::facade::mvcc::RelationalTransactionIntent;
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::transactions::{RecordRef, WorkerIntentBatch};

struct ResetGuard(fn());
impl Drop for ResetGuard {
    fn drop(&mut self) {
        (self.0)();
    }
}

/// Real Relational M1 witness: arms `M1_SKIP_RAW_CACHE_CLEAR` inside
/// `worth-relational-storage`'s `RelationalRegionResidency::try_evict` on the
/// exact same cold-reopen 14-partition eviction witness.
pub(super) fn verify_m1_relational_raw_cache_eviction_killed() {
    let _reset =
        ResetGuard(|| RelationalRuntime::certification_set_m1_skip_raw_cache_clear_for_test(false));
    let req = crate::workload::serial_request();
    let exec = ExecutionRequest::serial(&req);
    let main = BranchId("main".into());
    let tight = ResidencyBudget {
        head_working_set_bytes: 48 * 1024,
        historical_working_set_bytes: 32 * 1024,
        max_in_flight_fill_bytes: 64 * 1024,
        streaming_window_bytes: 16 * 1024,
    };
    let dir = tempfile::tempdir().unwrap();
    let loc = dir.path().join("m1-rel-home");
    let mut entities = Vec::new();
    {
        let fx = open_world_budgeted(&loc, tight, true, &exec);
        let rt = fx.home.relational().runtime();
        for p in 1..=14u32 {
            let mut batch = WorkerIntentBatch::new(format!("m1-rel-{p}"));
            for k in 0..2 {
                batch
                    .intents
                    .extend(create_in_partition((p as usize) * 10 + k, p, 2048).intents);
            }
            let out = crate::workload::commit(rt, &exec, &main, batch).unwrap();
            for rec in &out.changed_records {
                if let RecordRef::Entity(e) = *rec {
                    entities.push(e);
                }
            }
            rt.snapshots().release_snapshot(&out.snapshot).unwrap();
        }
        fx.home.checkpoint(&exec).unwrap();
        crate::durable_run::world::close(fx, &exec);
    }

    let run_scan = |skip_raw_clear: bool| -> (bool, u64, u64, u64) {
        RelationalRuntime::certification_set_m1_skip_raw_cache_clear_for_test(skip_raw_clear);
        let fx = open_world_budgeted(&loc, tight, false, &exec);
        let rt = fx.home.relational().runtime();
        let (_, basis) = rt.observe_branch(&rt.main_branch_identity()).unwrap();
        let mut all_ok = true;
        for &ent in &entities {
            let mut tx = rt
                .begin_branch_transaction(&basis, RelationalTransactionIntent::ordinary())
                .unwrap();
            if tx.read_entity(&exec, ent).is_err() {
                all_ok = false;
                break;
            }
        }
        drop(basis);
        let p = rt.inspect_what_happened().residency_pressure().unwrap();
        RelationalRuntime::certification_set_m1_skip_raw_cache_clear_for_test(false);
        crate::durable_run::world::close(fx, &exec);
        (
            all_ok,
            p.evictions_completed,
            p.raw_load_cache_bytes,
            p.head_borrowed_bytes,
        )
    };

    // Unmutated positive witness: evictions complete AND raw_head/raw_full caches drop to 0!
    let (ok, evictions, raw_bytes, borrowed) = run_scan(false);
    assert!(
        ok && evictions > 0 && raw_bytes == 0 && borrowed == 0,
        "M1 Relational unmutated witness must pass cleanly: ok={ok} evictions={evictions} raw={raw_bytes} borrowed={borrowed}"
    );

    // Real M1 mutant: skipping raw_head/raw_full clear during eviction leaks raw cache bytes!
    let (mut_ok, mut_evictions, mut_raw_bytes, _) = run_scan(true);
    assert!(
        mut_evictions > 0 && (mut_raw_bytes > 0 || !mut_ok),
        "M1 Relational mutant must expose leaked raw_head/raw_full cache bytes or budget exhaustion: ok={mut_ok} evictions={mut_evictions} raw={mut_raw_bytes}"
    );
    assert!(
        mut_raw_bytes > 0,
        "M1 Relational mutant must leave non-zero raw_load_cache_bytes after eviction"
    );
}

/// Real Relational M3 witness: injects omitted adjacency edge (`KindId(2)`) directly
/// into `seal_region_chunks` BEFORE `seal_chunk_image` hashes/persists the chunk,
/// AND verifies cold-vs-canonical summary scanning on the real persisted cold cell!
pub(super) fn verify_m3_relational_cold_adjacency_summary_killed() {
    let _reset = ResetGuard(|| {
        RelationalRuntime::certification_set_m3_omit_head_kind_for_test(None);
        RelationalRuntime::certification_set_m3_omit_adjacency_kind_for_test(None);
    });
    let req = crate::workload::serial_request();
    let exec = ExecutionRequest::serial(&req);
    let main = BranchId("main".into());
    let budget = ResidencyBudget {
        head_working_set_bytes: 512 * 1024,
        historical_working_set_bytes: 256 * 1024,
        max_in_flight_fill_bytes: 256 * 1024,
        streaming_window_bytes: 16 * 1024,
    };
    let dir = tempfile::tempdir().unwrap();
    let loc = dir.path().join("m3-rel-home");
    let (e1, e2);
    {
        let fx = open_world_budgeted(&loc, budget, true, &exec);
        let rt = fx.home.relational().runtime();
        let o1 = crate::workload::commit(rt, &exec, &main, crate::batches::create(1)).unwrap();
        let o2 = crate::workload::commit(rt, &exec, &main, crate::batches::create(2)).unwrap();
        let (RecordRef::Entity(a), RecordRef::Entity(b)) =
            (o1.changed_records[0].clone(), o2.changed_records[0].clone())
        else {
            panic!("entities")
        };
        (e1, e2) = (a, b);
        rt.snapshots().release_snapshot(&o1.snapshot).unwrap();
        rt.snapshots().release_snapshot(&o2.snapshot).unwrap();
        let rel =
            crate::workload::commit(rt, &exec, &main, crate::batches::relate(e1, e2, 1)).unwrap();
        rt.snapshots().release_snapshot(&rel.snapshot).unwrap();

        // Unmutated positive witness: real checkpoint seals REG8 chunks with complete summary.
        RelationalRuntime::certification_set_m3_omit_adjacency_kind_for_test(None);
        fx.home.checkpoint(&exec).unwrap();
        crate::durable_run::world::close(fx, &exec);
    }

    // Cold reopen: verify real persisted cold chunk passes cold-vs-canonical scan AND
    // cold verifier catches an omitted-edge summary forgery!
    let reopened = open_world_budgeted(&loc, budget, false, &exec);
    let rt = reopened.home.relational().runtime();
    let (summary_hits, canonical_hits, forged_caught) =
        rt.certification_verify_cold_adjacency_summary(&main, PartitionId::main(), KindId(2));
    assert_eq!((summary_hits, canonical_hits), (1, 1));
    assert!(
        forged_caught,
        "M3 cold verifier must catch omitted adjacency edge in persisted chunk summary"
    );

    // Real M3 producer mutant: dirty the partition and arm omitted-edge mutation inside
    // production `seal_region_chunks` -> production `seal_chunk_image` MUST refuse checkpoint!
    let o3 = crate::workload::commit(rt, &exec, &main, crate::batches::create(3)).unwrap();
    let RecordRef::Entity(e3) = o3.changed_records[0] else {
        panic!("entity 3")
    };
    rt.snapshots().release_snapshot(&o3.snapshot).unwrap();
    let rel2 =
        crate::workload::commit(rt, &exec, &main, crate::batches::relate(e1, e3, 2)).unwrap();
    rt.snapshots().release_snapshot(&rel2.snapshot).unwrap();
    RelationalRuntime::certification_set_m3_omit_adjacency_kind_for_test(Some(KindId(2)));
    let ckpt_res = reopened.home.checkpoint(&exec);
    RelationalRuntime::certification_set_m3_omit_adjacency_kind_for_test(None);
    assert!(
        ckpt_res.is_err(),
        "M3 omitted-edge mutation inside production seal_region_chunks MUST be refused before hashing"
    );

    // Clearing M3 allows the exact same dirty partition to seal cleanly!
    reopened.home.checkpoint(&exec).unwrap();
    crate::durable_run::world::close(reopened, &exec);
}
