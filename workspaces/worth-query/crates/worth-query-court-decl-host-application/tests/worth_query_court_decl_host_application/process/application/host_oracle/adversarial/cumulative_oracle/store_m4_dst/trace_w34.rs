//! Real-time barrier-driven NDJSON trace producers for Witness 3 (REAL chained
//! crash recovery with child-mirrored `PhysicalBarrierEvent` verification + REAL
//! stale-generation submission refusal against recovered Store's actual buffer
//! pool!) and Witness 4 (synchronized concurrent mid-preparation + REAL
//! `WalGroupFlushed` / `RootManifestReplaced` barrier ordering + exact `Archived`
//! refusal!).
use super::phys_ops::{self, WalRetirementAction, EXTENT_PAYLOAD_BYTES};
use super::s7_extent_crash::{read_pre_crash_gen, spawn_s7_kill_traced};
use super::trace_io::{M4TracePostState, M4TraceRecorder, TlaClaim};
use serde_json::json;
use std::path::Path;
use worth_execution::ExecutionRequest;
use worth_store::physical_runtime::certification::PhysicalResidencyDenial;
use worth_store::physical_runtime::certification::{
    read_mirrored_barriers, BarrierTraceScope, PhysicalBarrierEvent,
};
use worth_store::physical_runtime::{
    PhysicalRetirementDenial, RecordScanOutcome, RecordScanRequest,
};
use worth_store_physical_format::{
    ArenaExtentFrameIdentity, ExtentArenaId, ExtentArenaRange, PersistedRecordIdentity,
    RecordArtifactFile, RecordFrameCoordinate,
};

pub(super) fn produce_witness3_chained_crash_reclaim(out: &Path) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("home");
    let barrier_log = dir.path().join("barriers.ndjson");
    let req = crate::workload::serial_request();
    let mut rec = M4TraceRecorder::default();
    let mut s = M4TracePostState::default();

    // Crash 1: killed at seam 1 AFTER real production ReclaimIntentDurable fired!
    spawn_s7_kill_traced(dir.path(), 1, false, false, Some(&barrier_log));
    let pre_crash_gen = read_pre_crash_gen(dir.path());
    let b1 = read_mirrored_barriers(&barrier_log);
    assert!(b1
        .iter()
        .any(|e| matches!(e, PhysicalBarrierEvent::ReclaimIntentDurable { .. })));
    let b1_len = b1.len();
    let wal1: Vec<_> = phys_ops::produced_retirement_records(&root)
        .into_iter()
        .filter(|r| r.arena_range.is_some())
        .collect();
    assert_eq!(
        (wal1.len(), wal1[0].action),
        (1, WalRetirementAction::Intent)
    );
    let range = wal1[0].arena_range.unwrap();
    let candidate_root = wal1[0].release_roots.unwrap()[1];

    s.phase_gc = "intent";
    s.cell_state[1] = "retired";
    s.cell_state[2] = "retired";
    rec.push("ReclaimIntent", &[("extent", json!("gc"))], &s);
    s.crashed = true;
    s.pins_restored = false;
    rec.push("Crash", &[], &s);

    // Crash 2: killed at seam 4 AFTER real PinsRestored & FreeSpaceRootPublished fired!
    spawn_s7_kill_traced(dir.path(), 4, true, false, Some(&barrier_log));
    let b2_all = read_mirrored_barriers(&barrier_log);
    let b2 = &b2_all[b1_len..];
    assert!(
        b2.iter()
            .any(|e| matches!(e, PhysicalBarrierEvent::PinsRestored { .. }))
            && b2
                .iter()
                .any(|e| matches!(e, PhysicalBarrierEvent::FreeSpaceRootPublished { .. }))
    );
    let b2_len = b2_all.len();
    assert_eq!(phys_ops::catalog_root_generation(&root), candidate_root);

    s.recovery_stage = "staging";
    rec.push("BeginRecover", &[("buildId", json!("b1"))], &s);
    s.recovery_stage = "manifest_switch";
    rec.push("RecoverWal", &[("resolvedHead", json!(0))], &s);
    s.pins_restored = true;
    s.m4_rec = "pins_restored";
    rec.push("RecoverRestorePins", &[], &s);
    s.phase_gc = "fsroot";
    s.root_pub_gen += 1;
    s.m4_rec = "fsroot_resumed";
    rec.push("RecoverResumeFreeSpaceRoot", &[], &s);
    s.recovery_stage = "none";
    s.pins_restored = false;
    s.phase_gc = "fsroot_reopened";
    s.m4_rec = "none";
    rec.push("Crash", &[], &s);

    // Crash 3: reopened child settles fsroot_already_published -> ReclaimCompleteDurable with ZERO double-free!
    spawn_s7_kill_traced(dir.path(), 0, true, true, Some(&barrier_log));
    let b3_all = read_mirrored_barriers(&barrier_log);
    let b3 = &b3_all[b2_len..];
    assert!(
        b3.iter().any(|e| matches!(e, PhysicalBarrierEvent::PinsRestored { .. }))
            && b3.iter().any(|e| matches!(e, PhysicalBarrierEvent::RecoveryStage { stage, .. } if stage == "fsroot_already_published"))
            && b3.iter().any(|e| matches!(e, PhysicalBarrierEvent::ReclaimCompleteDurable { .. }))
            && !b3.iter().any(|e| matches!(e, PhysicalBarrierEvent::ExtentAdmittedToAllocator { .. })),
        "W3 Crash 3 must resume fsroot_already_published -> ReclaimCompleteDurable without double-free: {b3:?}"
    );
    let wal3: Vec<_> = phys_ops::produced_retirement_records(&root)
        .into_iter()
        .filter(|r| r.arena_range.is_some())
        .collect();
    assert_eq!(
        (wal3.len(), wal3[1].action),
        (2, WalRetirementAction::Completion)
    );
    let raw = std::fs::read(dir.path().join("reallocated")).unwrap();
    let reallocated_id = PersistedRecordIdentity::new(
        raw[..16].try_into().unwrap(),
        u64::from_le_bytes(raw[16..24].try_into().unwrap()),
    )
    .unwrap();
    let reused_route = phys_ops::current_extent_route(&root, reallocated_id);
    assert_eq!(
        [reused_route.arena, reused_route.offset, reused_route.length],
        range
    );

    s.recovery_stage = "staging";
    rec.push("BeginRecover", &[("buildId", json!("b1"))], &s);
    s.recovery_stage = "manifest_switch";
    rec.push("RecoverWal", &[("resolvedHead", json!(0))], &s);
    s.pins_restored = true;
    s.m4_rec = "pins_restored";
    rec.push("RecoverRestorePins", &[], &s);
    s.m4_rec = "fsroot_resumed";
    rec.push("RecoverResumeFreeSpaceRoot", &[], &s);
    s.fence_seq += 1;
    let g_settled = [s.root_pub_gen, s.fence_seq];
    s.phase_gc = "admitted";
    s.cell_state[1] = "free";
    s.cell_state[2] = "free";
    s.cell_gen[1] = g_settled;
    s.cell_gen[2] = g_settled;
    s.m4_rec = "complete_resumed";
    rec.push("RecoverResumeReclaimComplete", &[], &s);
    s.crashed = false;
    s.recovery_stage = "none";
    s.m4_rec = "none";
    rec.push("RecoverServing", &[], &s);

    s.cell_state[2] = "fresh";
    rec.push(
        "AllocateExtent",
        &[("range", json!({ "__set__": [3] }))],
        &s,
    );
    s.inflight.push(TlaClaim {
        cells: &[3],
        generation: g_settled,
    });
    rec.push(
        "WritebackIssue",
        &[
            ("range", json!({ "__set__": [3] })),
            ("gen", json!(g_settled)),
        ],
        &s,
    );
    s.inflight.clear();
    rec.push(
        "WritebackLand",
        &[
            ("range", json!({ "__set__": [3] })),
            ("gen", json!(g_settled)),
        ],
        &s,
    );
    s.crashed = true;
    s.pins_restored = false;
    rec.push("Crash", &[], &s);

    // Final reopen: record real PinsRestored, verify real persisted generation > pre_crash_gen,
    // AND submit a REAL stale-generation check to the recovered Store's actual buffer pool!
    let exec = ExecutionRequest::serial(&req);
    let scope = BarrierTraceScope::begin();
    phys_ops::with_physical_serving(&root, &exec, |serving| {
        let open_evs = scope.drain_events();
        assert!(
            open_evs
                .iter()
                .any(|e| matches!(e, PhysicalBarrierEvent::PinsRestored { .. })),
            "W3 final reopen must emit real PinsRestored: {open_evs:?}"
        );
        let arena_range =
            ExtentArenaRange::new(ExtentArenaId::new(range[0]).unwrap(), range[1], range[2])
                .unwrap();
        let residency = serving.certification_physical_residency();
        let active_gen = residency.active_arena_generation(arena_range);
        assert!(
            active_gen > pre_crash_gen,
            "W3: reopened persisted generation {active_gen:?} must exceed pre_crash_gen {pre_crash_gen:?}"
        );
        let mut scan = serving
            .records()
            .unwrap()
            .scan(RecordScanRequest::from_start())
            .unwrap();
        let mut scratch = vec![0u8; 1 << 16];
        let mut found = None;
        while let RecordScanOutcome::Batch(batch) = scan.read_next_into(&mut scratch).unwrap() {
            found = found.or(batch.records().iter().map(|r| r.record_id()).find(|id| {
                id.allocation_epoch() == reallocated_id.allocation_epoch()
                    && id.ordinal() == reallocated_id.ordinal()
            }));
            if batch.is_complete() {
                break;
            }
        }
        let rec_id = found.expect("reallocated record must survive Crash 3");
        assert_eq!(
            phys_ops::read_physical_record(serving, rec_id),
            vec![0xE7; EXTENT_PAYLOAD_BYTES]
        );
        assert!(matches!(
            serving.retire_displaced_segment(),
            Ok(()) | Err(PhysicalRetirementDenial::Absent)
        ));

        s.recovery_stage = "staging";
        rec.push("BeginRecover", &[("buildId", json!("b2"))], &s);
        s.recovery_stage = "manifest_switch";
        rec.push("RecoverWal", &[("resolvedHead", json!(0))], &s);
        s.pins_restored = true;
        s.m4_rec = "pins_restored";
        rec.push("RecoverRestorePins", &[], &s);
        s.m4_rec = "fsroot_resumed";
        rec.push("RecoverResumeFreeSpaceRoot", &[], &s);
        s.m4_rec = "complete_resumed";
        rec.push("RecoverResumeReclaimComplete", &[], &s);
        s.crashed = false;
        s.recovery_stage = "none";
        s.m4_rec = "none";
        rec.push("RecoverServing", &[], &s);

        // Pin the reallocated frame in the recovered Store's ACTUAL buffer pool and submit a
        // REAL stale pre-crash generation check -> observes real StaleWritebackRefused!
        let frame_coord = RecordFrameCoordinate::new(
            RecordArtifactFile::ExtentArena { arena: range[0] },
            range[1],
            4096,
        )
        .unwrap();
        let _pinned = residency.pin_exact(frame_coord).unwrap();
        let _ = scope.drain_events();
        assert_eq!(
            residency.require_arena_frame_identity(
                frame_coord,
                ArenaExtentFrameIdentity::new(arena_range, pre_crash_gen)
            ),
            Err(PhysicalResidencyDenial::StaleArenaGeneration),
            "W3: recovered Store buffer pool must refuse stale pre-crash generation"
        );
        let stale_evs = scope.drain_events();
        assert!(
            stale_evs
                .iter()
                .any(|e| matches!(e, PhysicalBarrierEvent::StaleWritebackRefused { .. })),
            "W3: stale-gen submission must emit real StaleWritebackRefused: {stale_evs:?}"
        );
        rec.push(
            "RefuseStaleWriteback",
            &[("range", json!({ "__set__": [3] })), ("gen", json!([0, 0]))],
            &s,
        );
    });
    drop(scope);
    rec.write_ndjson(out);
}
