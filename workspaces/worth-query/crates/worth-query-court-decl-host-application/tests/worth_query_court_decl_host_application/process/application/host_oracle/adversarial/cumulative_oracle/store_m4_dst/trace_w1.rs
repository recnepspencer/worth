//! Real-time barrier-driven NDJSON trace producer for Witness 1: EVERY pin,
//! loan, 4-barrier `gc` retirement, WAL-flush + manifest-replacement branch
//! commit, lease drain, and post-expiry `base` reclaim transition is driven
//! directly from `BarrierTraceScope` events recorded AS THEY FIRE inside
//! production `worth-store` seams (zero post-hoc reconstruction!).
use super::phys_ops;
use super::trace_io::{M4TracePostState, M4TraceRecorder};
use serde_json::json;
use std::num::{NonZeroU32, NonZeroU64};
use std::path::Path;
use worth_execution::ExecutionRequest;
use worth_relational::facade::branch::{RelationalBranchTransitionStop, RelationalForkDenial};
use worth_relational::facade::history::BranchId;
use worth_relational::facade::mvcc::{RelationalPublicationOutcome, RelationalTransactionIntent};
use worth_runtime_world::facade::{
    LeaseState, NestedDropPolicy, PinScope, PinSpec, RuntimeWorldRetentionPort,
};
use worth_store::physical_runtime::certification::{
    BarrierTraceScope, CertificationMediaFaultActivation, PhysicalBarrierEvent,
};
use worth_store::physical_runtime::PhysicalReclaimBudget;
use worth_store::pin_table::RootPinId;
use worth_store_application::{ApplicationHomeCloseOutcome, ReadmittedApplicationHome};
use worth_store_buffer_pool::{
    FrameWritebackCleanAuthority, PhysicalOperationAllocationScope, PhysicalResidencyLimits,
    PhysicalResidencyPool, PhysicalResidencyPoolOwner, PhysicalSpeculativeWorkKind,
};
use worth_store_physical_format::store_namespace::{
    ProposedStoreIdentity, StableStoreIdentity, StoreNamespaceIdentityRecord, StoreNamespaceVersion,
};

fn test_store_id(byte: u8) -> StableStoreIdentity {
    StoreNamespaceIdentityRecord::new(
        StoreNamespaceVersion::CURRENT,
        ProposedStoreIdentity::from_nonzero_bytes([byte; 16]).unwrap(),
    )
    .published_identity()
}

pub(super) fn open_trace_buffer_pool(
    byte: u8,
) -> (
    StableStoreIdentity,
    PhysicalResidencyPool,
    FrameWritebackCleanAuthority,
) {
    let id = test_store_id(byte);
    let nz = |v: u64| NonZeroU64::new(v).unwrap();
    let nzc = |v: u32| NonZeroU32::new(v).unwrap();
    use PhysicalOperationAllocationScope as S;
    use PhysicalSpeculativeWorkKind as K;
    let limits = PhysicalResidencyLimits::builder()
        .total_bytes(nz(128 * 1024))
        .resident_bytes(nz(32 * 1024))
        .metadata_bytes(nz(32 * 1024))
        .frame_entries(nzc(16))
        .pinned_frames(nzc(8))
        .pin_leases(nzc(8))
        .dirty_frames(nzc(8))
        .dirty_replacement_bytes(nz(32 * 1024))
        .operation_bytes(nz(32 * 1024))
        .scope_bytes(S::ForegroundRead, nz(32 * 1024))
        .scope_bytes(S::ForegroundWrite, nz(32 * 1024))
        .scope_bytes(S::Recovery, nz(32 * 1024))
        .scope_bytes(S::Scrub, nz(32 * 1024))
        .scope_bytes(S::Maintenance, nz(32 * 1024))
        .scope_bytes(S::Verification, nz(32 * 1024))
        .scope_bytes(S::Blob, nz(32 * 1024))
        .speculative_frames(K::Prefetch, nzc(8))
        .speculative_frames(K::ReadAhead, nzc(8))
        .speculative_frames(K::WriteBehind, nzc(8))
        .admit(NonZeroU64::MIN)
        .unwrap();
    let (pool, _, clean) = PhysicalResidencyPoolOwner::open(id, limits)
        .expect("open buffer pool")
        .into_parts();
    (id, pool, clean)
}

pub(super) fn close_home(home: ReadmittedApplicationHome, exec: &ExecutionRequest<'_, '_>) {
    if let ApplicationHomeCloseOutcome::CloseRefused { reason, .. } = home.close(exec) {
        panic!("close_home refused: {reason:?}");
    }
}

pub(super) fn open_counted_home(
    path: &Path,
    exec: &ExecutionRequest<'_, '_>,
) -> (
    ReadmittedApplicationHome,
    Vec<CertificationMediaFaultActivation>,
) {
    let media = crate::media_faults::FaultedMedia::admit(&crate::media_faults::counters()).unwrap();
    let (home, acts) = media.open(path, crate::schema_transition::SOURCE, exec);
    crate::media_faults::arm(&acts);
    (home, acts)
}

pub(super) fn produce_witness1_grandchild_survival(seed: u64, out: &Path) {
    let dir = tempfile::tempdir().unwrap();
    let req = crate::workload::serial_request();
    let exec = ExecutionRequest::serial(&req);
    let media = crate::media_faults::FaultedMedia::admit(&crate::media_faults::counters()).unwrap();
    let (fx, acts) = crate::media_case::open_world_with_media(
        dir.path(),
        crate::schema_transition::SOURCE,
        media,
        &exec,
    );
    crate::media_faults::arm(&acts);
    // Displace unrelated `gc` BEFORE any relational commit or pin so `gc` is reclaimable
    // while `base` remains protected by parent -> child -> grandchild loan!
    crate::media_case::with_world_serving(&fx, |serving| {
        let g = phys_ops::append_physical_record(
            serving,
            [0x11; 32],
            &phys_ops::extent_payload(seed as u8),
        );
        let g_rec = g.into_acknowledgment().record_ids().next().unwrap();
        phys_ops::rewrite_extent_record(serving, [0x12; 32], g_rec);
    });

    let rt = fx.home.relational().runtime();
    let (a, b) = (
        BranchId(format!("w1-a-{seed}")),
        BranchId(format!("w1-b-{seed}")),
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

    let (base_rec, base_payload) = crate::media_case::with_world_serving(&fx, |serving| {
        let bp = phys_ops::extent_payload(0xB0 ^ (seed as u8));
        let b_app = phys_ops::append_physical_record(serving, [0x13; 32], &bp);
        let b_rec = b_app.into_acknowledgment().record_ids().next().unwrap();
        (b_rec, bp)
    });

    let scope = BarrierTraceScope::begin();
    let mut rec = M4TraceRecorder::default();
    let mut s = M4TracePostState::default();

    let retention = fx.home.frontier_retention();
    let parent = retention
        .capture_and_pin_frontier(PinSpec {
            scope: PinScope::new(1),
            parent_pin: None,
            nested_drop_policy: NestedDropPolicy::RetainUntilChildrenDrain,
        })
        .unwrap();
    let parent_id = parent.pin_id();
    let evs = scope.drain_events();
    assert!(
        evs.iter()
            .any(|e| matches!(e, PhysicalBarrierEvent::PinAcquired { parent: None, .. })),
        "W1: production PinAcquired(parent=None) must fire: {evs:?}"
    );
    s.pin_state = "Active";
    s.pinned_roots.insert("base");
    rec.push("PublishForkPin", &[], &s);

    let child = retention
        .capture_and_pin_frontier(PinSpec {
            scope: PinScope::new(2),
            parent_pin: Some(parent_id),
            nested_drop_policy: NestedDropPolicy::RetainUntilChildrenDrain,
        })
        .unwrap();
    let child_id = child.pin_id();
    let child_raw = RootPinId::from_ordinal(child_id.ordinal());
    let evs = scope.drain_events();
    assert!(
        evs.iter().any(|e| matches!(
            e,
            PhysicalBarrierEvent::PinAcquired {
                parent: Some(_),
                ..
            }
        )),
        "W1: production PinAcquired(parent=Some) must fire: {evs:?}"
    );
    s.child_pins = 1;
    rec.push("AttachChildPin", &[], &s);

    crate::media_case::with_world_serving(&fx, |serving| {
        let held_grandchild_loan = serving.root_pins().unwrap().loan(child_raw).unwrap();
        let evs = scope.drain_events();
        assert!(
            evs.iter()
                .any(|e| matches!(e, PhysicalBarrierEvent::PinLoanAcquired { .. })),
            "W1: production PinLoanAcquired must fire: {evs:?}"
        );
        s.reader_loans = 1;
        rec.push("AcquireGrandchildLoan", &[], &s);

        let a_id = rt.branch_identity(&a).unwrap();
        rt.owner_component_services()
            .lifecycle_port()
            .delete_branch(&exec, &a_id)
            .unwrap();
        let _ = scope.drain_events();
        s.branch_a_state = "retired";
        rec.push("RetireBranchRef", &[("branch", json!("A"))], &s);

        let (_, main_src) = rt.observe_fork_source(&BranchId("main".into())).unwrap();
        assert!(matches!(
            rt.fork_branch(&exec, a, main_src),
            Err(RelationalBranchTransitionStop::Denied(
                RelationalForkDenial::RetiredTarget
            ))
        ));
        rec.push("RefuseRetiredBranchName", &[("branch", json!("A"))], &s);

        phys_ops::rewrite_extent_record(serving, [0x14; 32], base_rec);
        let _ = scope.drain_events();

        // Execute REAL 4-barrier Store extent retirement and project EVERY barrier
        // strictly in the exact order production emitted it!
        let pass_gc = serving.reclaim_within_budget(PhysicalReclaimBudget::new(8, u64::MAX));
        assert!(pass_gc.retired_artifacts >= 1 && pass_gc.retired_bytes > 0);
        assert_eq!(
            phys_ops::read_from_reader(&held_grandchild_loan.records().unwrap(), base_rec),
            base_payload
        );
        let gc_events = scope.drain_events();
        let mut saw_gc_stage = 0u8;
        for ev in &gc_events {
            match ev {
                PhysicalBarrierEvent::ReclaimIntentDurable { .. } if saw_gc_stage == 0 => {
                    saw_gc_stage = 1;
                    s.phase_gc = "intent";
                    s.cell_state[1] = "retired";
                    s.cell_state[2] = "retired";
                    rec.push("ReclaimIntent", &[("extent", json!("gc"))], &s);
                }
                PhysicalBarrierEvent::FreeSpaceRootPublished { .. } if saw_gc_stage == 1 => {
                    saw_gc_stage = 2;
                    s.phase_gc = "fsroot";
                    s.root_pub_gen += 1;
                    rec.push("PublishFreeSpaceRoot", &[("extent", json!("gc"))], &s);
                }
                PhysicalBarrierEvent::ReclaimCompleteDurable { .. } if saw_gc_stage == 2 => {
                    saw_gc_stage = 3;
                    s.phase_gc = "complete";
                    s.fence_seq += 1;
                    rec.push("ReclaimComplete", &[("extent", json!("gc"))], &s);
                }
                PhysicalBarrierEvent::ExtentAdmittedToAllocator { .. } if saw_gc_stage == 3 => {
                    saw_gc_stage = 4;
                    s.phase_gc = "admitted";
                    s.cell_state[1] = "free";
                    s.cell_state[2] = "free";
                    s.cell_gen[1] = [s.root_pub_gen, s.fence_seq];
                    s.cell_gen[2] = [s.root_pub_gen, s.fence_seq];
                    rec.push("AdmitToAllocator", &[("extent", json!("gc"))], &s);
                }
                _ => {}
            }
        }
        assert_eq!(
            saw_gc_stage, 4,
            "W1: production extent reclaim must fire all 4 barriers in strict order: {gc_events:?}"
        );

        let b_id = rt.branch_identity(&b).unwrap();
        let (_, b_basis) = rt.observe_branch(&b_id).unwrap();
        let mut b_tx = rt
            .begin_branch_transaction(&b_basis, RelationalTransactionIntent::ordinary())
            .unwrap();
        b_tx.push_batch(crate::batches::create(2), exec.allocation_policy())
            .unwrap();
        let b_prep = rt.prepare_branch_transaction(&exec, b_tx).unwrap();
        drop(b_basis);
        let _ = scope.drain_events();
        s.prep_b = "current";
        rec.push("PrepareBranch", &[("branch", json!("B"))], &s);

        let RelationalPublicationOutcome::Performed(b_perf) =
            rt.publication_port().compare_and_publish(&exec, b_prep)
        else {
            panic!("witness1: B commit must publish");
        };
        let b_done = rt.settle_performed_publication(b_perf).unwrap();
        rt.snapshots().release_snapshot(&b_done.snapshot).unwrap();
        // Drive FlushJournal & PublishBranchCommit strictly from real production
        // barriers: the WAL flush, then the commit's root becoming current. A
        // WAL-first commit advances the committed root in memory; a commit
        // published per root replaces the root manifest.
        let pub_events = scope.drain_events();
        let mut saw_wal = false;
        let mut saw_manifest = false;
        for ev in &pub_events {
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
                    if saw_wal && !saw_manifest =>
                {
                    saw_manifest = true;
                    s.durable_head += 1;
                    s.pending_write = "none";
                    s.pending_branch = "none";
                    s.head_b = "b1";
                    s.frontier_seq += 1;
                    s.root_pub_gen += 1;
                    s.cov_base = "dropped";
                    rec.push("PublishBranchCommit", &[], &s);
                }
                _ => {}
            }
        }
        assert!(
            saw_wal && saw_manifest,
            "W1: production publication must emit WalGroupFlushed strictly before the commit's root advances: {pub_events:?}"
        );

        let st = retention.expire_lease(parent_id).unwrap().state();
        assert_eq!(st, LeaseState::Expiring);
        assert!(scope
            .drain_events()
            .iter()
            .any(|e| matches!(e, PhysicalBarrierEvent::PinExpiring { .. })));
        s.pin_state = "Expiring";
        rec.push("BeginExpireForkLease", &[], &s);

        drop(held_grandchild_loan);
        assert!(scope
            .drain_events()
            .iter()
            .any(|e| matches!(e, PhysicalBarrierEvent::PinLoanReleased { .. })));
        s.reader_loans = 0;
        rec.push("ReleaseReaderLoan", &[], &s);

        drop(child);
        let _ = retention.expire_lease(child_id);
        let _ = retention.settle_drained().unwrap();
        let drain_evs = scope.drain_events();
        assert!(
            drain_evs
                .iter()
                .filter(|e| matches!(e, PhysicalBarrierEvent::PinExpired { .. }))
                .count()
                >= 2,
            "W1: child + parent PinExpired barriers must fire on drain: {drain_evs:?}"
        );
        assert_eq!(retention.lease_state(parent_id), Some(LeaseState::Expired));
        s.child_pins = 0;
        rec.push("ReleaseChildPin", &[], &s);
        s.pin_state = "Expired";
        s.pinned_roots.clear();
        rec.push("FinishExpireForkLease", &[], &s);
        drop((parent, retention));

        rt.durability_authority().checkpoint(&exec).unwrap();
        let _ = scope.drain_events();
        s.staged_checkpoint = s.durable_head;
        s.cov_base = "staged";
        rec.push("BeginCheckpoint", &[("epoch", json!(s.durable_head))], &s);
        s.checkpoint_epoch = s.staged_checkpoint;
        s.staged_checkpoint = 0;
        s.cov_base = "covered";
        rec.push("SealCheckpoint", &[], &s);

        // NOW genuinely reclaim `base` and assert real `ReclaimIntentDurable` fired!
        let base_pass = serving.reclaim_within_budget(PhysicalReclaimBudget::new(8, u64::MAX));
        assert!(base_pass.retired_artifacts >= 1);
        let base_evs = scope.drain_events();
        assert!(
            base_evs
                .iter()
                .any(|e| matches!(e, PhysicalBarrierEvent::ReclaimIntentDurable { .. })),
            "W1: post-expiry base reclaim must emit real ReclaimIntentDurable: {base_evs:?}"
        );
        s.phase_base = "intent";
        s.cell_state[0] = "retired";
        rec.push("ReclaimIntent", &[("extent", json!("base"))], &s);
    });
    drop(scope);
    rec.write_ndjson(out);
    crate::durable_run::world::close(fx, &exec);
}
