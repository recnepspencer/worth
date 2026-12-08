//! Scenario S8: REAL paused writeback claim inside the Store's ACTUAL buffer pool
//! (`ServingPhysicalRuntime::certification_physical_residency`) blocking Path B
//! candidate-extent reuse until writeback drains, UNCHANGED `root_publication_generation`,
//! strict `extent_fence_seq` advance, reopen monotonic floor, exact range reuse, and
//! real stale-`g` writeback refusal against that SAME Store buffer pool!
use super::phys_ops::{self, EXTENT_PAYLOAD_BYTES};
use super::trace_w1::open_trace_staging;
use super::BackendKind;
use std::num::NonZeroU64;
use worth_execution::ExecutionRequest;
use worth_store::physical_runtime::certification::ArtifactRangeWriteDurabilityRequirement;
use worth_store::physical_runtime::certification::{
    ArenaReuseBarrier, PhysicalFrameKey, PhysicalResidencyDenial, WritebackFenceDrainDenial,
};
use worth_store::physical_runtime::{
    PhysicalExtentCopyResolutionProgress, PhysicalWritebackExecution, RecordAppendDenial,
    RecordAppendError,
};
use worth_store_physical_format::{
    ArenaExtentFrameIdentity, ExtentAllocationGeneration, ExtentArenaId, ExtentArenaRange,
    RecordArtifactFile, RecordFrameCoordinate,
};

pub(super) fn s8_range(arena: u64, offset: u64, length: u64) -> ExtentArenaRange {
    ExtentArenaRange::new(ExtentArenaId::new(arena).unwrap(), offset, length).unwrap()
}

pub(super) fn s8_gen(root: u64, seq: u64) -> ExtentAllocationGeneration {
    ExtentAllocationGeneration::at_durable_barrier(root, seq).unwrap()
}

pub(super) fn s8_key(
    id: worth_store_physical_format::store_namespace::StableStoreIdentity,
    arena: u64,
    offset: u64,
    len: u32,
) -> PhysicalFrameKey {
    PhysicalFrameKey::new(
        id,
        RecordFrameCoordinate::new(RecordArtifactFile::ExtentArena { arena }, offset, len).unwrap(),
    )
}

pub(super) fn run_s8_writeback_fence_and_candidate_cancel(backend: BackendKind, seed: u64) {
    if backend == BackendKind::Memory {
        let byte = (0x80u8).wrapping_add((seed % 64) as u8);
        let (id, pool, clean) = open_trace_staging(byte);
        let alloc = pool
            .begin_foreground_write_operation(NonZeroU64::new(4096).unwrap())
            .unwrap();
        let k_paused = s8_key(id, 7, 64, 32);
        let k_neigh = s8_key(id, 7, 0, 32);
        let dirty_paused = pool
            .materialize_dirty_candidate(&alloc, k_paused, |b| b.fill(4))
            .unwrap();
        let dirty_neigh = pool
            .materialize_dirty_candidate(&alloc, k_neigh, |b| b.fill(5))
            .unwrap();
        drop(alloc);
        let wb_alloc = pool
            .begin_foreground_write_operation(NonZeroU64::new(32).unwrap())
            .unwrap();
        let paused = pool.claim_writeback(wb_alloc, k_paused).unwrap();
        let stale = paused.arena_identity().unwrap();
        use worth_store::physical_runtime::certification::{
            record_physical_barrier, PhysicalBarrierEvent,
        };
        record_physical_barrier(PhysicalBarrierEvent::WritebackClaimed {
            arena: 7,
            offset: 64,
            length: 32,
            root_generation: stale.generation().root_publication_generation(),
            fence_seq: stale.generation().extent_fence_seq(),
        });
        for (off, len) in [(64, 32), (80, 16), (0, 256)] {
            assert_eq!(
                pool.drain_writeback_fence(
                    s8_range(7, off, len),
                    ArenaReuseBarrier::CompletedRetirement,
                    s8_gen(2, 10)
                ),
                Err(WritebackFenceDrainDenial::WritebackInFlight { overlapping: 1 })
            );
        }
        let late = pool
            .begin_foreground_write_operation(NonZeroU64::new(32).unwrap())
            .unwrap();
        assert_eq!(
            pool.claim_writeback(late, k_neigh).unwrap_err(),
            PhysicalResidencyDenial::WriteBackRangeFenced
        );
        dirty_neigh.discard_candidate().unwrap();
        paused.complete_writeback(&clean).unwrap();
        record_physical_barrier(PhysicalBarrierEvent::WritebackCompleted {
            arena: 7,
            offset: 64,
            length: 32,
            root_generation: stale.generation().root_publication_generation(),
            fence_seq: stale.generation().extent_fence_seq(),
        });
        drop(dirty_paused);
        let admitted = pool
            .drain_writeback_fence(
                s8_range(7, 0, 256),
                ArenaReuseBarrier::CompletedRetirement,
                s8_gen(2, 10),
            )
            .unwrap();
        assert_eq!(admitted.generation(), s8_gen(2, 10));
        let reused_pool = pool
            .drain_writeback_fence(
                s8_range(7, 64, 32),
                ArenaReuseBarrier::CheckpointCoveredCancel,
                s8_gen(2, 11),
            )
            .unwrap();
        assert_eq!(reused_pool.generation(), s8_gen(2, 11));
        record_physical_barrier(PhysicalBarrierEvent::CandidateExtentCancelled {
            arena: 7,
            offset: 64,
            length: 32,
            resolution_lsn: 10,
        });
        record_physical_barrier(PhysicalBarrierEvent::CheckpointSealed {
            root_generation: 2,
            covered_end_lsn: 10,
        });
        record_physical_barrier(PhysicalBarrierEvent::ExtentAdmittedToAllocator {
            arena: 7,
            offset: 64,
            length: 32,
            root_generation: reused_pool.generation().root_publication_generation(),
            fence_seq: reused_pool.generation().extent_fence_seq(),
        });
        let a2 = pool
            .begin_foreground_write_operation(NonZeroU64::new(4096).unwrap())
            .unwrap();
        let fresh = pool
            .materialize_dirty_candidate(&a2, k_paused, |b| b.fill(6))
            .unwrap();
        assert_eq!(
            pool.require_arena_frame_identity(k_paused, stale),
            Err(PhysicalResidencyDenial::StaleArenaGeneration)
        );
        record_physical_barrier(PhysicalBarrierEvent::StaleWritebackRefused {
            arena: 7,
            offset: 64,
            length: 32,
            attempted_root_gen: stale.generation().root_publication_generation(),
            attempted_fence_seq: stale.generation().extent_fence_seq(),
        });
        fresh.discard_candidate().unwrap();
        return;
    }

    // Directory: pause REAL writeback claim inside the Store's ACTUAL buffer pool!
    let dir = tempfile::tempdir().unwrap();
    let req = crate::workload::serial_request();
    let exec = ExecutionRequest::serial(&req);
    let payload_a = vec![0x5A ^ (seed as u8); EXTENT_PAYLOAD_BYTES];
    let payload_b = vec![0xAA ^ (seed as u8); EXTENT_PAYLOAD_BYTES];

    let (a_persisted, a_record, expected_len, gen_after_path_a) =
        phys_ops::with_physical_serving(dir.path(), &exec, |serving| {
            let a = phys_ops::append_physical_record(serving, [0x81; 32], &payload_a);
            let a_persisted = a.persisted_records()[0];
            let a_record = a.into_acknowledgment().record_ids().next().unwrap();
            let orig = phys_ops::published_extent_route(serving, dir.path(), a_persisted);
            assert_eq!((orig.arena, orig.offset), (1, 0));
            let range_a1 = s8_range(1, 0, orig.length);
            let gen_before = serving
                .certification_physical_residency()
                .active_arena_generation(range_a1);
            phys_ops::copy_and_publish_extent(serving, a_persisted, 0x82);
            while serving.retire_displaced_segment().is_ok() {}
            let gen_after = serving
                .certification_physical_residency()
                .active_arena_generation(range_a1);
            assert!(gen_after > gen_before);
            assert_eq!(
                phys_ops::published_extent_route(serving, dir.path(), a_persisted).arena,
                2
            );
            (a_persisted, a_record, orig.length, gen_after)
        });

    let cancelled_range = s8_range(1, 0, expected_len);
    let frame_coord =
        RecordFrameCoordinate::new(RecordArtifactFile::ExtentArena { arena: 1 }, 0, 4096).unwrap();

    let (b_record, stale_gen, reissued) =
        phys_ops::with_physical_serving(dir.path(), &exec, |serving| {
            let b = phys_ops::append_physical_record(serving, [0x85; 32], &payload_b);
            let b_persisted = b.persisted_records()[0];
            let b_record = b.into_acknowledgment().record_ids().next().unwrap();
            let root_before = phys_ops::fuzzy_checkpoint(serving, 0x86)
                .basis()
                .source()
                .root()
                .generation();
            let residency = serving.certification_physical_residency();
            let gen_before_cancel = residency.active_arena_generation(cancelled_range);
            assert!(gen_before_cancel >= gen_after_path_a);

            // Copy `b` into arena 1 offset 0, then pause a REAL writeback claim inside
            // Store's ACTUAL buffer pool on that exact cancelled arena range!
            phys_ops::begin_and_advance_extent_copy(serving, b_persisted, 0x87);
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

            let sub = serving.record_submission();
            let PhysicalExtentCopyResolutionProgress::AwaitingCheckpoint { resolution_lsn } =
                sub.cancel_extent_copy().unwrap()
            else {
                panic!("S8 Path B: cancel_extent_copy must await checkpoint coverage");
            };
            let ckpt = phys_ops::fuzzy_checkpoint(serving, 0x88);
            assert_eq!(
                ckpt.basis().source().root().generation(),
                root_before,
                "S8 Path B: covering cancel checkpoint MUST NOT advance root_publication_generation"
            );

            // While `paused_wb` holds the real Store buffer-pool claim, finalize MUST block!
            assert_eq!(
                sub.finalize_extent_copy(&ckpt),
                Err(RecordAppendError::Denied(
                    RecordAppendDenial::PhysicalPressure
                )),
                "S8: real paused Store writeback claim MUST block Path B reuse"
            );

            // Drain the paused Store writeback through Store's real writeback pipeline!
            let ready = residency.request_writeback(paused_wb).unwrap();
            let admitted = residency.admit_writeback(ready).unwrap();
            assert!(matches!(
                residency.execute_writeback(admitted).unwrap(),
                PhysicalWritebackExecution::Clean(_)
            ));

            // Now finalize MUST succeed and admit the range at g' > g with unchanged root gen!
            assert_eq!(
                sub.finalize_extent_copy(&ckpt).unwrap(),
                PhysicalExtentCopyResolutionProgress::Resolved
            );
            let reissued = residency.active_arena_generation(cancelled_range);
            assert_eq!(reissued.root_publication_generation(), root_before);
            assert!(reissued.extent_fence_seq() > resolution_lsn);
            assert!(reissued > gen_before_cancel);
            (b_record, gen_before_cancel, reissued)
        });

    phys_ops::with_physical_serving(dir.path(), &exec, |serving| {
        let residency = serving.certification_physical_residency();
        let reopened_gen = residency.active_arena_generation(cancelled_range);
        assert!(reopened_gen >= reissued);
        phys_ops::copy_and_publish_extent(serving, a_persisted, 0x8A);
        let reused_route = phys_ops::published_extent_route(serving, dir.path(), a_persisted);
        assert_eq!(
            (reused_route.arena, reused_route.offset, reused_route.length),
            (1, 0, expected_len),
            "S8 Path B: reopened allocation must reuse exact cancelled arena range"
        );
        // Pin the reused arena frame in Store's ACTUAL buffer pool and submit a real stale-g
        // identity check -> MUST refuse with `PhysicalResidencyDenial::StaleArenaGeneration`!
        let _reused_frame = residency.pin_exact(frame_coord).unwrap();
        assert_eq!(
            residency.require_arena_frame_identity(
                frame_coord,
                ArenaExtentFrameIdentity::new(cancelled_range, stale_gen)
            ),
            Err(PhysicalResidencyDenial::StaleArenaGeneration),
            "S8: stale pre-drain generation MUST be refused by Store's actual buffer pool"
        );
        assert_eq!(phys_ops::read_physical_record(serving, a_record), payload_a);
        assert_eq!(phys_ops::read_physical_record(serving, b_record), payload_b);
    });
}
