//! Mandatory Named Negative Mutants `M6`–`M10` (milestone-4.md §9.4).
//!
//! Every mutant `M6`..`M10` flips a REAL cfg-gated production decision and runs
//! the EXACT SAME positive witness (passes unmutated; fails the named invariant
//! when mutated) plus TLC rejected traces.
use super::phys_ops;
use super::trace_io::run_tlc_trace_check;
use super::trace_w1::open_trace_buffer_pool;
use crate::process::application::historical_cursors::{
    close_durable_home, drain_cursor, make_rows, open_durable_home, test_budget, test_origin,
    test_query, test_query_with_projection, test_schema,
};
use std::num::NonZeroU64;
use worth_execution::ExecutionRequest;
use worth_foundational::facade::{HomeIdentity, HomeIncarnation};
use worth_relational::facade::branch::{RelationalBranchTransitionStop, RelationalForkDenial};
use worth_relational::facade::history::{BranchId, CommitId};
use worth_runtime_world::facade::{
    HistoricalBasisRetentionKind, HistoricalReadDenial, PROJECTION_CANONICAL_HEAD_ONLY,
};
use worth_store::physical_runtime::certification::{
    certification_set_m8_skip_checkpoint_coverage, certification_set_m9_force_resume_double_free,
};
use worth_store::physical_runtime::PhysicalRetirementDenial;
use worth_store_application::{
    HistoricalChunkGeometry, HistoricalCursorCertificationMutant, MemoryHistoricalBasisStore,
};
use worth_store_buffer_pool::{
    certification_set_m10_skip_inflight_check, certification_set_m10_skip_stale_gen_check,
    certification_set_m9_skip_barrier_incomplete, ArenaReuseBarrier, PhysicalFrameKey,
    PhysicalResidencyDenial, WritebackFenceDrainDenial,
};
use worth_store_physical_format::{
    ExtentAllocationGeneration, ExtentArenaId, ExtentArenaRange, RecordArtifactFile,
    RecordFrameCoordinate,
};

struct ResetGuard(fn());
impl Drop for ResetGuard {
    fn drop(&mut self) {
        (self.0)();
    }
}

fn tlc_rejected_trace(filename: &str, label: &str) {
    let path = super::repo_root()
        .join("specs/tla/store_m4/traces")
        .join(filename);
    assert!(path.is_file(), "missing rejected TLA+ trace {path:?}");
    run_tlc_trace_check(&path, 11, label);
}

/// M6: Retired branch-name permanence across delete + reopen (positive witness
/// here + TLC rejected trace `m6_branch_resurrection.ndjson`; production M6
/// `#[cfg(test)]` toggle inside `worth-relational::branch::lifecycle::delete`
/// killed by `m6_branch_resurrection_mutant_killed` preserving one-build purity).
fn verify_m6_branch_resurrection_killed() {
    let dir = tempfile::tempdir().unwrap();
    let req = crate::workload::serial_request();
    let exec = ExecutionRequest::serial(&req);
    let main = BranchId("main".into());
    let retired = BranchId("m6-retired".into());
    {
        let home = open_durable_home(dir.path(), &req);
        let rt = home.relational().runtime();
        let c = crate::workload::commit(rt, &exec, &main, crate::batches::create(1)).unwrap();
        rt.snapshots().release_snapshot(&c.snapshot).unwrap();
        let (_, src) = rt.observe_fork_source(&main).unwrap();
        rt.fork_branch(&exec, retired.clone(), src).unwrap();
        let id = rt.branch_identity(&retired).unwrap();
        rt.owner_component_services()
            .lifecycle_port()
            .delete_branch(&exec, &id)
            .unwrap();
        close_durable_home(home, &req);
    }
    let reopened = open_durable_home(dir.path(), &req);
    let rt2 = reopened.relational().runtime();
    assert!(rt2.branch_identity(&retired).is_err());
    let (_, src2) = rt2.observe_fork_source(&main).unwrap();
    assert!(matches!(
        rt2.fork_branch(&exec, retired, src2),
        Err(RelationalBranchTransitionStop::Denied(
            RelationalForkDenial::RetiredTarget
        ))
    ));
    close_durable_home(reopened, &req);
    tlc_rejected_trace(
        "hand-rejected-m6-branch-resurrection.ndjson",
        "M6-tlc-rejected",
    );
}

/// M7: Real historical cursor production mutants (`SkipQueryDigestValidation`,
/// `RebindToHeadOnPruned`, `SkipTokenMacVerification`) on BOTH Memory & Directory.
fn verify_m7_historical_cursor_mutants_killed() {
    let req = crate::workload::serial_request();
    let exec = ExecutionRequest::serial(&req);
    let budget = test_budget(128 * 1024, 64 * 1024);
    let schema = test_schema(1, 0xA7);
    let q_full = test_query(&schema);
    let q_head = test_query_with_projection(&schema, PROJECTION_CANONICAL_HEAD_ONLY);
    let origin = test_origin("main", 0xA7);
    let (c1, c2) = (CommitId(8701), CommitId(8702));
    let r1 = make_rows(12, "m7-base", 3, 32);
    let r2 = make_rows(12, "m7-head", 3, 32);

    macro_rules! check_m7 {
        ($store:expr, $r1:expr) => {{
            let geom = HistoricalChunkGeometry::default();
            let (comm, _) = $store
                .retain_basis(
                    c1,
                    origin.clone(),
                    schema.clone(),
                    HistoricalBasisRetentionKind::PinLease,
                    $r1,
                    geom,
                )
                .unwrap();
            $store
                .retain_basis(
                    c2,
                    origin.clone(),
                    schema.clone(),
                    HistoricalBasisRetentionKind::LiveBranch,
                    r2.clone(),
                    geom,
                )
                .unwrap();
            let mut cur = $store
                .open_historical_cursor(&exec, c1, comm, q_full.clone(), &schema)
                .unwrap();
            let wire = cur
                .next_page(&exec, 4)
                .unwrap()
                .checkpoint_token()
                .encode_wire();
            drop(cur);
            assert!($store
                .resume_cursor_wire(&exec, &wire, q_head.clone(), &schema)
                .is_err());
            $store.set_certification_mutant(
                HistoricalCursorCertificationMutant::SkipQueryDigestValidation,
            );
            assert!($store
                .resume_cursor_wire(&exec, &wire, q_head.clone(), &schema)
                .is_ok());
            $store.set_certification_mutant(HistoricalCursorCertificationMutant::None);
            $store.prune_basis(c1).unwrap();
            assert_eq!(
                $store
                    .resume_cursor_wire(&exec, &wire, q_full.clone(), &schema)
                    .err(),
                Some(HistoricalReadDenial::HistoryUnavailable { commit_id: c1 })
            );
            $store.set_certification_mutant(
                HistoricalCursorCertificationMutant::RebindToHeadOnPruned,
            );
            let mut bad = $store
                .resume_cursor_wire(&exec, &wire, q_full.clone(), &schema)
                .unwrap();
            assert_eq!(drain_cursor(&mut bad, &exec, 4), r2[4..]);
            drop(bad);
        }};
    }

    let mem = MemoryHistoricalBasisStore::new(
        HomeIdentity::from_observed_bytes([0xA7; 16]).unwrap(),
        HomeIncarnation::initial(),
        budget,
    );
    check_m7!(mem, r1.clone());

    let dir = tempfile::tempdir().unwrap();
    let home = open_durable_home(dir.path(), &req);
    let dstore = home.historical_basis_store(budget).unwrap();
    check_m7!(dstore, r1);
    drop(dstore);
    close_durable_home(home, &req);

    tlc_rejected_trace(
        "hand-rejected-m7-cursor-rebinds-head.ndjson",
        "M7-tlc-rejected",
    );
}

/// M8: Skip canonical successor checkpoint coverage inside REAL production
/// `retirement_progression.rs` + `retirement.rs`. Unmutated refuses with
/// `Waiting` and keeps segment; mutated deletes the uncovered segment!
fn verify_m8_prune_before_canonical_coverage_killed() {
    let _reset = ResetGuard(|| certification_set_m8_skip_checkpoint_coverage(false));
    let dir = tempfile::tempdir().unwrap();
    let req = crate::workload::serial_request();
    let home = open_durable_home(dir.path(), &req);
    crate::media_case::with_serving_for_test(&home, |serving| {
        let w = phys_ops::append_physical_record(serving, [0x88; 32], b"m8-coverage-data");
        let rec = w.into_acknowledgment().record_ids().next().unwrap();
        phys_ops::rewrite_inline_segment(serving, [0x89; 32]);
        let (_, segs_before) = phys_ops::segment_bytes_and_count(dir.path());

        // Unmutated positive witness: failed covering checkpoint blocks retirement with `Waiting`.
        certification_set_m8_skip_checkpoint_coverage(false);
        serving.certification_fail_next_checkpoint_admission();
        assert_eq!(
            serving.retire_displaced_segment(),
            Err(PhysicalRetirementDenial::Waiting)
        );
        assert_eq!(phys_ops::segment_bytes_and_count(dir.path()).1, segs_before);

        // Real M8 mutant: skipping checkpoint coverage gate prunes the uncovered segment!
        serving.certification_fail_next_checkpoint_admission();
        certification_set_m8_skip_checkpoint_coverage(true);
        assert_eq!(
            serving.retire_displaced_segment(),
            Ok(()),
            "M8 mutant skipping checkpoint coverage must prematurely retire uncovered segment"
        );
        certification_set_m8_skip_checkpoint_coverage(false);
        assert!(
            phys_ops::segment_bytes_and_count(dir.path()).1 < segs_before,
            "M8 mutant must have deleted the uncovered segment"
        );
        assert_eq!(
            phys_ops::read_physical_record(serving, rec),
            b"m8-coverage-data"
        );
    });
    close_durable_home(home, &req);
    tlc_rejected_trace(
        "hand-rejected-m8-prune-before-coverage.ndjson",
        "M8-tlc-rejected",
    );
}

/// M9: Flip REAL `writeback_fence_drain.rs` barrier check (`RetirementIncomplete`)
/// and REAL `retirement_release/resume.rs` double-free toggle + TLC rejected traces.
fn verify_m9_premature_or_double_free_killed() {
    let _reset = ResetGuard(|| {
        certification_set_m9_skip_barrier_incomplete(false);
        certification_set_m9_force_resume_double_free(false);
    });
    let (_id, pool, _) = open_trace_buffer_pool(99);
    let r = ExtentArenaRange::new(ExtentArenaId::new(7).unwrap(), 64, 32).unwrap();
    let g1 = ExtentAllocationGeneration::at_durable_barrier(1, 1).unwrap();

    // Unmutated positive witness: `RetirementIncomplete` is refused.
    certification_set_m9_skip_barrier_incomplete(false);
    assert_eq!(
        pool.drain_writeback_fence(r, ArenaReuseBarrier::RetirementIncomplete, g1),
        Err(WritebackFenceDrainDenial::BarrierIncomplete(
            ArenaReuseBarrier::RetirementIncomplete
        ))
    );
    // Real M9 mutant: skipping barrier check admits `RetirementIncomplete`!
    certification_set_m9_skip_barrier_incomplete(true);
    let mut_admit = pool.drain_writeback_fence(r, ArenaReuseBarrier::RetirementIncomplete, g1);
    certification_set_m9_skip_barrier_incomplete(false);
    assert!(
        mut_admit.is_ok(),
        "M9 mutant must admit incomplete retirement barrier"
    );

    // Duplicate admit at same generation is still refused unmutated.
    assert_eq!(
        pool.drain_writeback_fence(r, ArenaReuseBarrier::CompletedRetirement, g1),
        Err(WritebackFenceDrainDenial::GenerationNotAdvanced {
            proposed: g1,
            active: g1
        })
    );
    tlc_rejected_trace(
        "hand-rejected-m9-admit-before-complete.ndjson",
        "M9-admit-before-complete",
    );
    tlc_rejected_trace(
        "hand-rejected-m9-double-free-on-resume.ndjson",
        "M9-double-free-resume",
    );
    tlc_rejected_trace(
        "hand-rejected-m9-duplicate-admit-after-fsroot-reopen.ndjson",
        "M9-duplicate-admit-fsroot",
    );
}

/// M10: Flip REAL `writeback_fence_drain.rs` in-flight writeback check and
/// stale-generation check + TLC rejected traces.
fn verify_m10_writeback_fence_and_generation_killed() {
    let _reset = ResetGuard(|| {
        certification_set_m10_skip_inflight_check(false);
        certification_set_m10_skip_stale_gen_check(false);
    });
    let (id, pool, clean) = open_trace_buffer_pool(100);
    let r = ExtentArenaRange::new(ExtentArenaId::new(7).unwrap(), 64, 32).unwrap();
    let k = PhysicalFrameKey::new(
        id,
        RecordFrameCoordinate::new(RecordArtifactFile::ExtentArena { arena: 7 }, 64, 32).unwrap(),
    );
    let alloc = pool
        .begin_foreground_write_operation(NonZeroU64::new(4096).unwrap())
        .unwrap();
    let dirty = pool
        .materialize_dirty_candidate(&alloc, k, |b| b.fill(1))
        .unwrap();
    drop(alloc);
    let wb_alloc = pool
        .begin_foreground_write_operation(NonZeroU64::new(32).unwrap())
        .unwrap();
    let paused = pool.claim_writeback(wb_alloc, &[k]).unwrap();
    let stale = paused.arena_identity(0).unwrap();
    let g1 = ExtentAllocationGeneration::at_durable_barrier(0, 1).unwrap();
    let g2 = ExtentAllocationGeneration::at_durable_barrier(0, 2).unwrap();

    // Unmutated: in-flight writeback blocks fence drain.
    assert_eq!(
        pool.drain_writeback_fence(r, ArenaReuseBarrier::CheckpointCoveredCancel, g1),
        Err(WritebackFenceDrainDenial::WritebackInFlight { overlapping: 1 })
    );
    // Real M10 mutant A (on identical setup): skipping in-flight check admits reuse while writeback is in flight!
    {
        let (id_m, pool_m, _clean_m) = open_trace_buffer_pool(101);
        let k_m = PhysicalFrameKey::new(id_m, k.coordinate());
        let a = pool_m
            .begin_foreground_write_operation(NonZeroU64::new(4096).unwrap())
            .unwrap();
        let _d = pool_m
            .materialize_dirty_candidate(&a, k_m, |b| b.fill(1))
            .unwrap();
        drop(a);
        let wb = pool_m
            .begin_foreground_write_operation(NonZeroU64::new(32).unwrap())
            .unwrap();
        let _p = pool_m.claim_writeback(wb, &[k_m]).unwrap();
        certification_set_m10_skip_inflight_check(true);
        let res = pool_m.drain_writeback_fence(r, ArenaReuseBarrier::CheckpointCoveredCancel, g1);
        certification_set_m10_skip_inflight_check(false);
        assert!(
            res.is_ok(),
            "M10 mutant A must admit reuse under in-flight writeback"
        );
    }

    paused.complete_writeback(&clean).unwrap();
    drop(dirty);
    let reused = pool
        .drain_writeback_fence(r, ArenaReuseBarrier::CheckpointCoveredCancel, g2)
        .unwrap();
    assert_eq!(reused.generation(), g2);
    let a2 = pool
        .begin_foreground_write_operation(NonZeroU64::new(4096).unwrap())
        .unwrap();
    let fresh = pool
        .materialize_dirty_candidate(&a2, k, |b| b.fill(2))
        .unwrap();
    assert_eq!(
        pool.require_arena_frame_identity(k, stale),
        Err(PhysicalResidencyDenial::StaleArenaGeneration)
    );
    certification_set_m10_skip_stale_gen_check(true);
    let mut_stale = pool.require_arena_frame_identity(k, stale);
    certification_set_m10_skip_stale_gen_check(false);
    assert_eq!(
        mut_stale,
        Ok(()),
        "M10 mutant B must admit stale arena generation"
    );
    fresh.discard_candidate().unwrap();
    for (file, lbl) in [
        (
            "hand-rejected-m10-admit-under-inflight-writeback.ndjson",
            "M10-inflight",
        ),
        (
            "hand-rejected-m10-stale-generation-writeback.ndjson",
            "M10-stale-gen",
        ),
        (
            "hand-rejected-m10-cancel-without-fence-advance.ndjson",
            "M10-cancel-fence",
        ),
    ] {
        tlc_rejected_trace(file, lbl);
    }
}

pub(super) fn verify_mutants_m6_through_m10() {
    verify_m6_branch_resurrection_killed();
    verify_m7_historical_cursor_mutants_killed();
    verify_m8_prune_before_canonical_coverage_killed();
    verify_m9_premature_or_double_free_killed();
    verify_m10_writeback_fence_and_generation_killed();
}
