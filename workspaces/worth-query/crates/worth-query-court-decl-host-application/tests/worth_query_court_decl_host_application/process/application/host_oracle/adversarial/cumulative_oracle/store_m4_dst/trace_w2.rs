//! Real-time barrier-driven NDJSON trace producer for Witness 2: pauses a REAL
//! writeback claim inside the Store's ACTUAL buffer pool (NO standalone pool!),
//! observes the real Store generation (NEVER caller-supplied!), observes real
//! `WritebackFenceBlocked` -> `WritebackCompleted` -> `WritebackFenceDrained`
//! + `ExtentAdmittedToAllocator` with UNCHANGED `root_publication_generation`,
//! exact range reuse, and real `StaleWritebackRefused` against Store's own pool!
use super::phys_ops::{self, EXTENT_PAYLOAD_BYTES};
use super::trace_io::{M4TracePostState, M4TraceRecorder, TlaClaim};
use serde_json::json;
use std::path::Path;
use worth_store::physical_runtime::certification::PhysicalResidencyDenial;
use worth_store::physical_runtime::certification::{
    ArtifactRangeWriteDurabilityRequirement, BarrierTraceScope, PhysicalBarrierEvent,
};
use worth_store::physical_runtime::{
    PhysicalExtentCopyResolutionProgress, PhysicalWritebackExecution, RecordAppendDenial,
    RecordAppendError,
};
use worth_store_physical_format::{
    ArenaExtentFrameIdentity, ExtentArenaId, ExtentArenaRange, RecordArtifactFile,
    RecordFrameCoordinate,
};

pub(super) fn produce_witness2_writeback_fence(seed: u64, out: &Path) {
    let dir = tempfile::tempdir().unwrap();
    let req = crate::workload::serial_request();
    let exec = worth_execution::ExecutionRequest::serial(&req);
    let payload_a = vec![0x5A ^ (seed as u8); EXTENT_PAYLOAD_BYTES];
    let payload_b = vec![0xAA ^ (seed as u8); EXTENT_PAYLOAD_BYTES];

    let (a_persisted, expected_len) =
        phys_ops::with_physical_serving(dir.path(), &exec, |serving| {
            let a = phys_ops::append_physical_record(serving, [0x20; 32], &payload_a);
            let a_persisted = a.persisted_records()[0];
            let orig = phys_ops::published_extent_route(serving, dir.path(), a_persisted);
            phys_ops::copy_and_publish_extent(serving, a_persisted, 0x21);
            while serving.retire_displaced_segment().is_ok() {}
            (a_persisted, orig.length)
        });

    let mut rec = M4TraceRecorder::default();
    let mut s = M4TracePostState::default();
    let cand_range =
        ExtentArenaRange::new(ExtentArenaId::new(1).unwrap(), 0, expected_len).unwrap();
    let frame_coord =
        RecordFrameCoordinate::new(RecordArtifactFile::ExtentArena { arena: 1 }, 0, 4096).unwrap();

    let (real_reissued, stale_gen, g0) =
        phys_ops::with_physical_serving(dir.path(), &exec, |serving| {
            let b = phys_ops::append_physical_record(serving, [0x24; 32], &payload_b);
            let b_persisted = b.persisted_records()[0];
            let root_before = phys_ops::fuzzy_checkpoint(serving, 0x25)
                .basis()
                .source()
                .root()
                .generation();
            let residency = serving.certification_physical_residency();
            let gen_before = residency.active_arena_generation(cand_range);
            phys_ops::begin_and_advance_extent_copy(serving, b_persisted, 0x26);

            let scope = BarrierTraceScope::begin();
            // Pause a REAL writeback claim inside the Store's ACTUAL buffer pool!
            let lease = residency.pin_exact(frame_coord).unwrap();
            let dirty = residency
                .admit_dirty_frame(lease, |src, dst| dst.copy_from_slice(src))
                .unwrap();
            let paused_wb = residency
                .prepare_writeback(
                    dirty,
                    ArtifactRangeWriteDurabilityRequirement::FileDataSynchronization,
                )
                .unwrap();
            let claim_evs = scope.drain_events();
            let (claimed_root, claimed_seq) = claim_evs
                .iter()
                .find_map(|e| match *e {
                    PhysicalBarrierEvent::WritebackClaimed {
                        arena: 1,
                        root_generation,
                        fence_seq,
                        ..
                    } => Some((root_generation, fence_seq)),
                    _ => None,
                })
                .unwrap_or_else(|| {
                    panic!("W2: Store buffer pool must emit WritebackClaimed: {claim_evs:?}")
                });
            assert_eq!(claimed_root, gen_before.root_publication_generation());
            assert_eq!(claimed_seq, gen_before.extent_fence_seq());
            let g0 = [0u64, 0u64];
            s.inflight.push(TlaClaim {
                cells: &[3, 4],
                generation: g0,
            });
            rec.push(
                "WritebackIssue",
                &[("range", json!({ "__set__": [3, 4] })), ("gen", json!(g0))],
                &s,
            );

            // Cancel candidate extent -> real production CandidateExtentCancelled event!
            let sub = serving.record_submission();
            let PhysicalExtentCopyResolutionProgress::AwaitingCheckpoint { resolution_lsn } =
                sub.cancel_extent_copy().unwrap()
            else {
                panic!("W2: cancel_extent_copy must await checkpoint");
            };
            let cancel_evs = scope.drain_events();
            assert!(
                cancel_evs.iter().any(|e| matches!(
                    e,
                    PhysicalBarrierEvent::CandidateExtentCancelled {
                        arena: 1,
                        resolution_lsn: rlsn,
                        ..
                    } if *rlsn == resolution_lsn
                )),
                "W2: cancel_extent_copy must emit real CandidateExtentCancelled: {cancel_evs:?}"
            );
            s.phase_cand = "cancelled";
            s.cov_cand = "dropped";
            s.fence_seq += 1;
            s.cell_state[3] = "retired";
            rec.push("CancelCandidateExtent", &[], &s);

            let ckpt = phys_ops::fuzzy_checkpoint(serving, 0x27);
            assert_eq!(
                ckpt.basis().source().root().generation(),
                root_before,
                "W2: Path B checkpoint must NOT publish a new root"
            );
            let _ = scope.drain_events();
            s.cov_cand = "covered";
            rec.push("CoverCancelCheckpoint", &[], &s);

            // Real Store finalize MUST be blocked by the paused claim inside Store's own pool!
            assert_eq!(
                sub.finalize_extent_copy(&ckpt),
                Err(RecordAppendError::Denied(
                    RecordAppendDenial::PhysicalPressure
                ))
            );
            let blocked_evs = scope.drain_events();
            assert!(
                blocked_evs.iter().any(|e| matches!(
                    e,
                    PhysicalBarrierEvent::WritebackFenceBlocked {
                        arena: 1,
                        overlapping: 1,
                        ..
                    }
                )),
                "W2: Store buffer pool must emit real WritebackFenceBlocked: {blocked_evs:?}"
            );

            // Execute & complete the real Store writeback -> real WritebackCompleted event!
            let ready = residency.request_writeback(paused_wb).unwrap();
            let admitted = residency.admit_writeback(ready).unwrap();
            assert!(matches!(
                residency.execute_writeback(admitted).unwrap(),
                PhysicalWritebackExecution::Clean(_)
            ));
            let land_evs = scope.drain_events();
            assert!(
                land_evs.iter().any(|e| matches!(
                    e,
                    PhysicalBarrierEvent::WritebackCompleted { arena: 1, .. }
                )),
                "W2: execute_writeback must emit real WritebackCompleted: {land_evs:?}"
            );
            s.inflight.clear();
            rec.push(
                "WritebackLand",
                &[("range", json!({ "__set__": [3, 4] })), ("gen", json!(g0))],
                &s,
            );

            // Now finalize MUST succeed -> real WritebackFenceDrained + ExtentAdmittedToAllocator!
            assert_eq!(
                sub.finalize_extent_copy(&ckpt).unwrap(),
                PhysicalExtentCopyResolutionProgress::Resolved
            );
            let admit_evs = scope.drain_events();
            let (admitted_root, admitted_seq) = admit_evs
                .iter()
                .find_map(|e| match *e {
                    PhysicalBarrierEvent::ExtentAdmittedToAllocator {
                        arena: 1,
                        root_generation,
                        fence_seq,
                        ..
                    } => Some((root_generation, fence_seq)),
                    _ => None,
                })
                .unwrap_or_else(|| {
                    panic!("W2: finalize must emit real ExtentAdmittedToAllocator: {admit_evs:?}")
                });
            assert!(admit_evs.iter().any(|e| matches!(
                e,
                PhysicalBarrierEvent::WritebackFenceDrained { arena: 1, .. }
            )));
            let real_reissued = residency.active_arena_generation(cand_range);
            assert_eq!(admitted_root, root_before);
            assert_eq!(admitted_root, real_reissued.root_publication_generation());
            assert_eq!(admitted_seq, real_reissued.extent_fence_seq());
            assert!(real_reissued.extent_fence_seq() > resolution_lsn);
            assert!(real_reissued > gen_before);

            s.phase_cand = "admitted";
            s.cell_state[3] = "free";
            s.cell_gen[3] = [0, 1];
            rec.push("AdmitToAllocator", &[("extent", json!("cand"))], &s);
            drop(scope);
            (real_reissued, gen_before, g0)
        });

    phys_ops::with_physical_serving(dir.path(), &exec, |serving| {
        let scope = BarrierTraceScope::begin();
        let residency = serving.certification_physical_residency();
        let reopened_gen = residency.active_arena_generation(cand_range);
        assert!(reopened_gen >= real_reissued);
        phys_ops::copy_and_publish_extent(serving, a_persisted, 0x28);
        let reused_route = phys_ops::published_extent_route(serving, dir.path(), a_persisted);
        assert_eq!(
            (reused_route.arena, reused_route.offset, reused_route.length),
            (1, 0, expected_len)
        );
        let _ = scope.drain_events();
        s.cell_state[3] = "fresh";
        rec.push(
            "AllocateExtent",
            &[("range", json!({ "__set__": [4] }))],
            &s,
        );

        // Pin the reused frame in Store's ACTUAL buffer pool and submit a real stale-gen check!
        let _reused_frame = residency.pin_exact(frame_coord).unwrap();
        assert_eq!(
            residency.require_arena_frame_identity(
                frame_coord,
                ArenaExtentFrameIdentity::new(cand_range, stale_gen)
            ),
            Err(PhysicalResidencyDenial::StaleArenaGeneration)
        );
        let stale_evs = scope.drain_events();
        assert!(
            stale_evs.iter().any(|e| matches!(
                e,
                PhysicalBarrierEvent::StaleWritebackRefused { arena: 1, .. }
            )),
            "W2: stale-generation submission to Store buffer pool must emit StaleWritebackRefused: {stale_evs:?}"
        );
        rec.push(
            "RefuseStaleWriteback",
            &[("range", json!({ "__set__": [3, 4] })), ("gen", json!(g0))],
            &s,
        );
    });
    rec.write_ndjson(out);
}
