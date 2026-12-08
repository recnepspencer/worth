//! Real-time barrier-driven NDJSON trace producer for Witness 5 (real retained
//! cursor + real Relational branch commit + real durable fork pin + real crash
//! + reopen + resume + expire + REAL `prune_basis` emitting `RetireHistoryPrefix`
//! strictly from the prune seam, NOT after consolidation!).
use super::trace_io::{M4TracePostState, M4TraceRecorder};
use super::trace_w1::{close_home, open_counted_home};
use serde_json::json;
use std::path::Path;
use worth_execution::ExecutionRequest;
use worth_relational::facade::config::ResidencyBudget;
use worth_relational::facade::history::{BranchId, CommitId};
use worth_relational::facade::identity::KindId;
use worth_relational::facade::mvcc::{RelationalPublicationOutcome, RelationalTransactionIntent};
use worth_relational::facade::schema::{SchemaId, SchemaVersionId};
use worth_runtime_world::facade::{
    BranchOriginIdentity, CanonicalKeyDomain, HistoricalBasisRetentionKind,
    HistoricalQueryContract, HistoricalReadDenial, LeaseState, NestedDropPolicy, PinScope, PinSpec,
    RuntimeWorldRetentionPort, SchemaVersionIdentity, ORDERING_CANONICAL_ASC,
    PROJECTION_CANONICAL_FULL,
};
use worth_store::physical_runtime::certification::{BarrierTraceScope, PhysicalBarrierEvent};
use worth_store_application::HistoricalChunkGeometry;

pub(super) fn produce_witness5_retained_cursor(seed: u64, out: &Path) {
    let dir = tempfile::tempdir().unwrap();
    let req = crate::workload::serial_request();
    let exec = ExecutionRequest::serial(&req);
    let budget = ResidencyBudget {
        head_working_set_bytes: 128 * 1024,
        historical_working_set_bytes: 64 * 1024,
        max_in_flight_fill_bytes: 64 * 1024,
        streaming_window_bytes: 16 * 1024,
    };
    let schema = SchemaVersionIdentity::new(
        SchemaId("m4.trace".into()),
        SchemaVersionId(1),
        [0x51 ^ (seed as u8); 32],
    )
    .unwrap();
    let query = HistoricalQueryContract::new(
        schema.clone(),
        CanonicalKeyDomain::Entity,
        Some(KindId(7)),
        PROJECTION_CANONICAL_FULL,
        ORDERING_CANONICAL_ASC,
    );
    let branch_a = BranchId(format!("w5-a-{seed}"));
    let branch_b = BranchId(format!("w5-b-{seed}"));
    let origin = BranchOriginIdentity::from_owner(branch_b.clone(), [0x52; 32]).unwrap();
    let geom = HistoricalChunkGeometry {
        rows_per_chunk: 4,
        inline_history_limit: 2,
        continuation_page_versions: 2,
        layered_initial: true,
    };
    let rows_base = crate::process::application::historical_cursors::make_rows(
        8,
        &format!("base-{seed}"),
        3,
        24,
    );
    let rows_b1 = crate::process::application::historical_cursors::make_rows(
        8,
        &format!("b1-head-{seed}"),
        3,
        24,
    );

    let mut rec = M4TraceRecorder::default();
    let mut s = M4TracePostState::default();

    let (wire, fork_pin_id, expected_commits) = {
        let (home, _acts) = open_counted_home(dir.path(), &exec);
        let rt = home.relational().runtime();
        let c0 = crate::workload::commit(
            rt,
            &exec,
            &BranchId("main".into()),
            crate::batches::create(1),
        )
        .unwrap();
        rt.snapshots().release_snapshot(&c0.snapshot).unwrap();
        let (_, src_a) = rt.observe_fork_source(&BranchId("main".into())).unwrap();
        rt.fork_branch(&exec, branch_a.clone(), src_a).unwrap();
        let (_, src_b) = rt.observe_fork_source(&BranchId("main".into())).unwrap();
        rt.fork_branch(&exec, branch_b.clone(), src_b).unwrap();

        let scope = BarrierTraceScope::begin();
        let store = home.historical_basis_store(budget).unwrap();
        let (comm, _) = store
            .retain_basis(
                CommitId(1),
                origin.clone(),
                schema.clone(),
                HistoricalBasisRetentionKind::PinLease,
                rows_base.clone(),
                geom,
            )
            .unwrap();
        let _ = scope.drain_events();
        let mut cur = store
            .open_historical_cursor(&exec, CommitId(1), comm, query.clone(), &schema)
            .unwrap();
        let wire = cur
            .next_page(&exec, 2)
            .unwrap()
            .checkpoint_token()
            .encode_wire();
        drop(cur);
        assert!(scope.drain_events().iter().any(|e| matches!(
            e,
            PhysicalBarrierEvent::RetainedBasisTokenIssued { commit_id: 1 }
        )));
        s.token_basis = "base";
        rec.push("IssueRetainedBasisToken", &[("branch", json!("B"))], &s);

        let ret = home.frontier_retention();
        let fork_pin = ret
            .capture_and_pin_frontier(PinSpec {
                scope: PinScope::new(50),
                parent_pin: None,
                nested_drop_policy: NestedDropPolicy::RetainUntilChildrenDrain,
            })
            .unwrap();
        let (fork_pin_id, _) = fork_pin.into_catalog_pin();
        assert_eq!(ret.lease_state(fork_pin_id), Some(LeaseState::Active));
        assert!(scope
            .drain_events()
            .iter()
            .any(|e| matches!(e, PhysicalBarrierEvent::PinAcquired { parent: None, .. })));
        drop(ret);
        s.pin_state = "Active";
        s.pinned_roots.insert("base");
        rec.push("PublishForkPin", &[], &s);

        let b_id = rt.branch_identity(&branch_b).unwrap();
        let (_, b_basis) = rt.observe_branch(&b_id).unwrap();
        let mut b_tx = rt
            .begin_branch_transaction(&b_basis, RelationalTransactionIntent::ordinary())
            .unwrap();
        b_tx.push_batch(crate::batches::create(22), exec.allocation_policy())
            .unwrap();
        let b_prep = rt.prepare_branch_transaction(&exec, b_tx).unwrap();
        drop(b_basis);
        let _ = scope.drain_events();
        s.prep_b = "current";
        rec.push("PrepareBranch", &[("branch", json!("B"))], &s);

        let RelationalPublicationOutcome::Performed(b_perf) =
            rt.publication_port().compare_and_publish(&exec, b_prep)
        else {
            panic!("W5: real branch B commit must publish");
        };
        let b_done = rt.settle_performed_publication(b_perf).unwrap();
        rt.snapshots().release_snapshot(&b_done.snapshot).unwrap();
        let pub_evs = scope.drain_events();
        let (mut saw_wal, mut saw_man) = (false, false);
        for ev in &pub_evs {
            match ev {
                PhysicalBarrierEvent::WalGroupFlushed { .. } if !saw_wal => {
                    saw_wal = true;
                    s.prep_b = "none";
                    s.pending_branch = "B";
                    s.pending_write = "journal_unflushed";
                    rec.push("BeginBranchCommit", &[("branch", json!("B"))], &s);
                    s.pending_write = "journal_flushed_pre_manifest";
                    rec.push("FlushJournal", &[], &s);
                }
                PhysicalBarrierEvent::CommittedRootAdvanced { .. }
                | PhysicalBarrierEvent::RootManifestReplaced { .. }
                    if saw_wal && !saw_man =>
                {
                    saw_man = true;
                    s.durable_head = 1;
                    s.pending_write = "none";
                    s.pending_branch = "none";
                    s.head_b = "b1";
                    s.frontier_seq = 1;
                    s.root_pub_gen = 1;
                    rec.push("PublishBranchCommit", &[], &s);
                }
                _ => {}
            }
        }
        assert!(
            saw_wal && saw_man,
            "W5: missing real WAL/manifest barriers: {pub_evs:?}"
        );

        store
            .retain_basis(
                CommitId(2),
                origin,
                schema.clone(),
                HistoricalBasisRetentionKind::LiveBranch,
                rows_b1,
                geom,
            )
            .unwrap();

        let a_id = rt.branch_identity(&branch_a).unwrap();
        rt.owner_component_services()
            .lifecycle_port()
            .delete_branch(&exec, &a_id)
            .unwrap();
        s.branch_a_state = "retired";
        s.cov_base = "dropped";
        rec.push("RetireBranchRef", &[("branch", json!("A"))], &s);

        rt.durability_authority().checkpoint(&exec).unwrap();
        s.staged_checkpoint = 1;
        s.cov_base = "staged";
        rec.push("BeginCheckpoint", &[("epoch", json!(1))], &s);
        s.checkpoint_epoch = 1;
        s.staged_checkpoint = 0;
        s.cov_base = "covered";
        rec.push("SealCheckpoint", &[], &s);

        // Consolidate CommitId(1) WITHOUT falsely emitting RetireHistoryPrefix!
        let _ = scope.drain_events();
        assert_eq!(store.consolidate_basis(CommitId(1)).unwrap().0, comm);
        assert!(
            !scope.drain_events().iter().any(|e| matches!(
                e,
                PhysicalBarrierEvent::HistoryPrefixRetired { commit_id } if *commit_id == 1
            )),
            "W5: consolidate_basis(CommitId(1)) must NOT emit HistoryPrefixRetired"
        );
        let commit_count = crate::workload::artifacts_of(&exec, rt).len();
        drop((store, scope));
        drop(home);
        (wire, fork_pin_id, commit_count)
    };

    s.crashed = true;
    s.pins_restored = false;
    rec.push("Crash", &[], &s);

    // Reopen inside BarrierTraceScope: assert real PinsRestored fired before serving!
    let scope2 = BarrierTraceScope::begin();
    let home2 = crate::durable_run::open(dir.path(), &exec).unwrap();
    let open_evs = scope2.drain_events();
    assert!(
        open_evs.iter().any(
            |e| matches!(e, PhysicalBarrierEvent::PinsRestored { live_pins } if *live_pins >= 1)
        ),
        "W5 reopen must emit real PinsRestored: {open_evs:?}"
    );
    let rt2 = home2.relational().runtime();
    assert_eq!(
        crate::workload::artifacts_of(&exec, rt2).len(),
        expected_commits
    );
    assert!(rt2.branch_identity(&branch_a).is_err());
    let ret2 = home2.frontier_retention();
    assert_eq!(ret2.lease_state(fork_pin_id), Some(LeaseState::Active));

    s.recovery_stage = "staging";
    rec.push("BeginRecover", &[("buildId", json!("b1"))], &s);
    s.recovery_stage = "manifest_switch";
    rec.push("RecoverWal", &[("resolvedHead", json!(1))], &s);
    s.pins_restored = true;
    s.m4_rec = "pins_restored";
    rec.push("RecoverRestorePins", &[], &s);
    s.m4_rec = "fsroot_resumed";
    rec.push("RecoverResumeFreeSpaceRoot", &[], &s);
    s.m4_rec = "complete_resumed";
    rec.push("RecoverResumeReclaimComplete", &[], &s);
    s.crashed = false;
    s.recovery_stage = "none";
    s.recovered_head = 1;
    s.m4_rec = "none";
    rec.push("RecoverServing", &[], &s);

    let store2 = home2.historical_basis_store(budget).unwrap();
    let mut resumed = store2
        .resume_cursor_wire(&exec, &wire, query.clone(), &schema)
        .unwrap();
    assert!(scope2
        .drain_events()
        .iter()
        .any(|e| matches!(e, PhysicalBarrierEvent::CursorResumed { commit_id: 1 })));
    s.cursor_loan = "base";
    rec.push("ResumeCursor", &[], &s);
    let tail =
        crate::process::application::historical_cursors::drain_cursor(&mut resumed, &exec, 3);
    assert_eq!(tail, rows_base[2..]);
    drop(resumed);
    assert!(scope2
        .drain_events()
        .iter()
        .any(|e| matches!(e, PhysicalBarrierEvent::CursorLoanReleased { commit_id: 1 })));
    s.cursor_loan = "none";
    rec.push("ReleaseCursorLoan", &[], &s);

    assert_eq!(
        ret2.expire_lease(fork_pin_id).unwrap().state(),
        LeaseState::Expired
    );
    assert!(scope2
        .drain_events()
        .iter()
        .any(|e| matches!(e, PhysicalBarrierEvent::PinExpired { .. })));
    drop(ret2);
    s.pin_state = "Expiring";
    rec.push("BeginExpireForkLease", &[], &s);
    s.pin_state = "Expired";
    s.pinned_roots.clear();
    rec.push("FinishExpireForkLease", &[], &s);

    // Emit RetireHistoryPrefix strictly from REAL `prune_basis` HistoryPrefixRetired barrier!
    store2.prune_basis(CommitId(1)).unwrap();
    let prune_evs = scope2.drain_events();
    assert!(
        prune_evs.iter().any(|e| matches!(
            e,
            PhysicalBarrierEvent::HistoryPrefixRetired { commit_id: 1 }
        )),
        "W5: prune_basis must emit real HistoryPrefixRetired: {prune_evs:?}"
    );
    s.retained_floor = 1;
    rec.push("RetireHistoryPrefix", &[("newFloor", json!(1))], &s);
    s.phase_base = "intent";
    s.cell_state[0] = "retired";
    rec.push("ReclaimIntent", &[("extent", json!("base"))], &s);

    assert_eq!(
        store2
            .resume_cursor_wire(&exec, &wire, query, &schema)
            .err(),
        Some(HistoricalReadDenial::HistoryUnavailable {
            commit_id: CommitId(1)
        })
    );
    assert!(scope2.drain_events().iter().any(|e| matches!(
        e,
        PhysicalBarrierEvent::CursorResumeRefused { commit_id: 1 }
    )));
    rec.push("ResumeCursorRefused", &[], &s);
    assert!(rec.len() >= 18);
    drop(scope2);
    rec.write_ndjson(out);
    drop(store2);
    close_home(home2, &exec);
}
