//! Real-time barrier-driven NDJSON trace producer for Witness 4 (synchronized
//! concurrent mid-preparation + REAL `WalGroupFlushed` / `RootManifestReplaced`
//! barrier ordering + exact `Archived` refusal) and the TLC driver validating
//! all 5 witnesses + seeded Memory/Directory scenarios.
use super::trace_io::{
    project_seeded_barriers_to_tlc_trace, run_tlc_trace_check, M4TracePostState, M4TraceRecorder,
};
use super::trace_w1::{close_home, open_counted_home, produce_witness1_grandchild_survival};
use super::trace_w2::produce_witness2_writeback_fence;
use super::trace_w34::produce_witness3_chained_crash_reclaim;
use super::trace_w5::produce_witness5_retained_cursor;
use super::{
    s10_scale, s1_evict, s2_placement, s3_budget, s4_branches, s5_cursors, s6_reclaim,
    s7_extent_crash, s8_generation, s9_concurrent, BackendKind,
};
use serde_json::json;
use std::path::Path;
use std::sync::{Arc, Barrier};
use worth_execution::ExecutionRequest;
use worth_relational::facade::branch::RelationalBranchLifecyclePosture;
use worth_relational::facade::history::BranchId;
use worth_relational::facade::mvcc::{
    RelationalPublicationDenial, RelationalPublicationOutcome, RelationalTransactionIntent,
};
use worth_relational::facade::runtime::RelationalRuntime;
use worth_store::physical_runtime::certification::{BarrierTraceScope, PhysicalBarrierEvent};

/// Witness 4: Synchronized concurrent mid-preparation A & B + REAL production
/// `WalGroupFlushed` strictly before `RootManifestReplaced` barrier emission +
/// exact `RelationalPublicationDenial::Archived` refusal!
pub(super) fn produce_witness4_concurrent_prep_archive(seed: u64, out: &Path) {
    let dir = tempfile::tempdir().unwrap();
    let req = crate::workload::serial_request();
    let exec = ExecutionRequest::serial(&req);
    let (home, _acts) = open_counted_home(dir.path(), &exec);
    let rt = home.relational().runtime();
    let (a, b) = (
        BranchId(format!("w4-a-{seed}")),
        BranchId(format!("w4-b-{seed}")),
    );
    let c0 = crate::workload::commit(
        rt,
        &exec,
        &BranchId("main".into()),
        crate::batches::create(1),
    )
    .unwrap();
    rt.snapshots().release_snapshot(&c0.snapshot).unwrap();
    let (_, src_a) = rt.observe_fork_source(&BranchId("main".into())).unwrap();
    rt.fork_branch(&exec, a.clone(), src_a).unwrap();
    let (_, src_b) = rt.observe_fork_source(&BranchId("main".into())).unwrap();
    rt.fork_branch(&exec, b.clone(), src_b).unwrap();

    let scope = BarrierTraceScope::begin();
    let mut rec = M4TraceRecorder::default();
    let mut s = M4TracePostState::default();
    let (a_id, b_id) = (
        rt.branch_identity(&a).unwrap(),
        rt.branch_identity(&b).unwrap(),
    );

    // Synchronize A & B genuinely INSIDE `prepare_branch_transaction`!
    let (a_ref, b_ref) = (&a_id, &b_id);
    let mid_prep = Arc::new(Barrier::new(2));
    let (prep_a, prep_b) = std::thread::scope(|th| {
        let ba = Arc::clone(&mid_prep);
        let ha = th.spawn(move || {
            let rq = crate::workload::serial_request();
            let ex = ExecutionRequest::serial(&rq);
            let (_, basis) = rt.observe_branch(a_ref).unwrap();
            let mut tx = rt
                .begin_branch_transaction(&basis, RelationalTransactionIntent::ordinary())
                .unwrap();
            tx.push_batch(crate::batches::create(10), ex.allocation_policy())
                .unwrap();
            RelationalRuntime::certification_arm_preparation_rendezvous_for_test(ba);
            rt.prepare_branch_transaction(&ex, tx).unwrap()
        });
        let bb = Arc::clone(&mid_prep);
        let hb = th.spawn(move || {
            let rq = crate::workload::serial_request();
            let ex = ExecutionRequest::serial(&rq);
            let (_, basis) = rt.observe_branch(b_ref).unwrap();
            let mut tx = rt
                .begin_branch_transaction(&basis, RelationalTransactionIntent::ordinary())
                .unwrap();
            tx.push_batch(crate::batches::create(20), ex.allocation_policy())
                .unwrap();
            RelationalRuntime::certification_arm_preparation_rendezvous_for_test(bb);
            rt.prepare_branch_transaction(&ex, tx).unwrap()
        });
        (ha.join().unwrap(), hb.join().unwrap())
    });
    s.prep_a = "current";
    rec.push("PrepareBranch", &[("branch", json!("A"))], &s);
    s.prep_b = "current";
    rec.push("PrepareBranch", &[("branch", json!("B"))], &s);

    // Publish A & B strictly from real drained production WAL + manifest barriers!
    let publish_observed =
        |rec: &mut M4TraceRecorder, s: &mut M4TracePostState, branch: &'static str, prep| {
            let _ = scope.drain_events();
            let RelationalPublicationOutcome::Performed(perf) =
                rt.publication_port().compare_and_publish(&exec, prep)
            else {
                panic!("W4: branch {branch} commit must publish");
            };
            let done = rt.settle_performed_publication(perf).unwrap();
            rt.snapshots().release_snapshot(&done.snapshot).unwrap();
            let evs = scope.drain_events();
            let (mut saw_wal, mut saw_man) = (false, false);
            for ev in &evs {
                match ev {
                    PhysicalBarrierEvent::WalGroupFlushed { .. } if !saw_wal => {
                        saw_wal = true;
                        if branch == "A" {
                            s.prep_a = "none";
                        } else {
                            s.prep_b = "none";
                        }
                        s.pending_branch = branch;
                        s.pending_write = "journal_unflushed";
                        rec.push("BeginBranchCommit", &[("branch", json!(branch))], s);
                        s.pending_write = "journal_flushed_pre_manifest";
                        rec.push("FlushJournal", &[], s);
                    }
                    PhysicalBarrierEvent::CommittedRootAdvanced { .. }
                    | PhysicalBarrierEvent::RootManifestReplaced { .. }
                        if saw_wal && !saw_man =>
                    {
                        saw_man = true;
                        s.durable_head += 1;
                        s.pending_write = "none";
                        s.pending_branch = "none";
                        if branch == "A" {
                            s.head_a = "a1";
                            s.prep_b = "stale";
                        } else {
                            s.head_b = "b1";
                            s.cov_base = "dropped";
                        }
                        s.frontier_seq += 1;
                        s.root_pub_gen += 1;
                        rec.push("PublishBranchCommit", &[], s);
                    }
                    _ => {}
                }
            }
            assert!(
                saw_wal && saw_man,
                "W4 {branch}: missing real WAL/manifest barriers: {evs:?}"
            );
        };
    publish_observed(&mut rec, &mut s, "A", prep_a);
    publish_observed(&mut rec, &mut s, "B", prep_b);

    let (_, a_basis2) = rt.observe_branch(&a_id).unwrap();
    let mut tx_a2 = rt
        .begin_branch_transaction(&a_basis2, RelationalTransactionIntent::ordinary())
        .unwrap();
    tx_a2
        .push_batch(crate::batches::create(30), exec.allocation_policy())
        .unwrap();
    let prep_a2 = rt.prepare_branch_transaction(&exec, tx_a2).unwrap();
    drop(a_basis2);
    s.prep_a = "current";
    rec.push("PrepareBranch", &[("branch", json!("A"))], &s);

    rt.owner_component_services()
        .lifecycle_port()
        .archive_branch(&exec, &a_id)
        .unwrap();
    assert_eq!(
        rt.branch_reference_state(&a).unwrap().lifecycle_posture(),
        RelationalBranchLifecyclePosture::Archived
    );
    s.branch_a_state = "archived";
    rec.push("ArchiveBranch", &[("branch", json!("A"))], &s);

    assert!(matches!(
        rt.publication_port().compare_and_publish(&exec, prep_a2),
        RelationalPublicationOutcome::Denied(RelationalPublicationDenial::Archived)
    ));
    s.prep_a = "none";
    rec.push("RefuseStaleCandidate", &[("branch", json!("A"))], &s);
    drop(scope);
    rec.write_ndjson(out);
    close_home(home, &exec);
}

pub(super) fn run_all_production_traces_and_validate_in_tlc() {
    let tmp = tempfile::tempdir().unwrap();
    let out_dir = super::m4_trace_dir().unwrap_or_else(|| tmp.path().to_path_buf());
    std::fs::create_dir_all(&out_dir).unwrap();

    let witnesses: [(&str, fn(u64, &Path)); 5] = [
        (
            "w1-grandchild-survival.ndjson",
            produce_witness1_grandchild_survival,
        ),
        (
            "w2-writeback-fence.ndjson",
            produce_witness2_writeback_fence,
        ),
        ("w3-chained-crash-reclaim.ndjson", |_, p| {
            produce_witness3_chained_crash_reclaim(p)
        }),
        (
            "w4-concurrent-prep-archive.ndjson",
            produce_witness4_concurrent_prep_archive,
        ),
        (
            "w5-retained-cursor.ndjson",
            produce_witness5_retained_cursor,
        ),
    ];
    for (idx, (name, producer)) in witnesses.iter().enumerate() {
        let path = out_dir.join(name);
        producer(idx as u64, &path);
        run_tlc_trace_check(&path, 0, &format!("production-witness-{}", idx + 1));
    }

    let scenarios: [(&str, fn(BackendKind, u64)); 10] = [
        ("s1", s1_evict::run_s1_eviction_and_rewarm),
        (
            "s2",
            s2_placement::run_s2_single_group_fanout_and_paged_reopen,
        ),
        ("s3", s3_budget::run_s3_exhaustion_and_cancellation),
        (
            "s4",
            s4_branches::run_s4_home_fork_pins_and_branch_lifecycle,
        ),
        (
            "s5",
            s5_cursors::run_s5_historical_cursors_and_index_discard,
        ),
        ("s6", s6_reclaim::run_s6_safe_reclamation_and_space_return),
        (
            "s7",
            s7_extent_crash::run_s7_chained_crash_reclamation_and_reuse,
        ),
        (
            "s8",
            s8_generation::run_s8_writeback_fence_and_candidate_cancel,
        ),
        ("s9", s9_concurrent::run_s9_concurrent_prep_and_archive_race),
        ("s10", s10_scale::run_s10_lightweight_headroom_probe),
    ];
    let mut written = Vec::with_capacity(20);
    for (idx, (sname, runner)) in scenarios.iter().enumerate() {
        for (b_idx, (btag, backend)) in [
            ("mem", BackendKind::Memory),
            ("dir", BackendKind::Directory),
        ]
        .iter()
        .enumerate()
        {
            let name = format!("seeded-{btag}-{sname}.ndjson");
            let scope = BarrierTraceScope::begin();
            runner(*backend, 100 + (idx * 2 + b_idx) as u64);
            let evs = scope.drain_events();
            drop(scope);
            let projected = project_seeded_barriers_to_tlc_trace(&evs).unwrap_or_else(|| {
                panic!("{name}: seeded scenario emitted no projectable barriers: {evs:?}")
            });
            let path = out_dir.join(&name);
            projected.write_ndjson(&path);
            written.push((name, path));
        }
    }
    // Validate ALL 20 seeded projections (S1-S10 x Memory & Directory) in TLC
    // using a bounded 4-worker JVM pool so parallel TLC runs stay deterministic.
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|th| {
        for _ in 0..4usize {
            let (written_ref, next_ref) = (&written, &next);
            th.spawn(move || loop {
                let i = next_ref.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some((name, path)) = written_ref.get(i) else {
                    break;
                };
                run_tlc_trace_check(path, 0, name);
            });
        }
    });
}
