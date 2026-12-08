//! Scenario S7: REAL physical extent retirement chained-crash at seam 1 (after
//! durable `ReclaimIntent`) & seam 4 (after `RecoverResumeFreeSpaceRoot` before
//! `RecoverResumeReclaimComplete`), single completion settlement, exact-range
//! reuse at strictly increased generation `g' > pre_crash_gen`, second crash +
//! reopen byte survival proving zero double-free, plus `DurableHistoricalCrashCut`.
use super::phys_ops::{self, WalRetirementAction, EXTENT_PAYLOAD_BYTES};
use super::s8_generation::{s8_gen, s8_key, s8_range};
use super::trace_w1::open_trace_staging;
use super::BackendKind;
use crate::process::application::historical_cursors::{
    close_durable_home, drain_cursor, make_rows, open_durable_home, test_budget, test_origin,
    test_query, test_schema,
};
use std::num::NonZeroU64;
use std::path::Path;
use worth_execution::ExecutionRequest;
use worth_relational::facade::history::CommitId;
use worth_runtime_world::facade::{HistoricalBasisRetentionKind, HistoricalReadDenial};
use worth_store::physical_runtime::certification::BarrierTraceScope;
use worth_store::physical_runtime::certification::{
    ArenaReuseBarrier, PhysicalResidencyDenial, WritebackFenceDrainDenial,
};
use worth_store::physical_runtime::{
    PhysicalRetirementDenial, RecordScanOutcome, RecordScanRequest,
};
use worth_store_application::{DurableHistoricalCrashCut, HistoricalChunkGeometry};
use worth_store_physical_format::{
    ArenaExtentFrameIdentity, ExtentAllocationGeneration, PersistedRecordIdentity,
};

const CHILD_TEST: &str = "process::application::host_oracle::adversarial::cumulative_oracle::store_m4_dst::s7_extent_crash::m4_s7_extent_release_child";
const ENV_DIR: &str = "M4_S7_RELEASE_DIR";
const ENV_SEAM: &str = "M4_S7_RELEASE_SEAM";
const ENV_RESUME: &str = "M4_S7_RELEASE_RESUME";
const ENV_REALLOC: &str = "M4_S7_RELEASE_REALLOC";
pub(super) const ENV_BARRIER_LOG: &str = "M4_S7_BARRIER_LOG";
const REALLOC_BYTE: u8 = 0xE7;

pub(super) fn spawn_s7_kill_traced(
    dir: &Path,
    seam: u8,
    resume: bool,
    realloc: bool,
    barrier_log: Option<&Path>,
) {
    let reached = dir.join("reached");
    let _ = std::fs::remove_file(&reached);
    let mut cmd = std::process::Command::new(std::env::current_exe().unwrap());
    cmd.args(["--exact", CHILD_TEST, "--ignored", "--nocapture"])
        .env(ENV_DIR, dir)
        .env(ENV_SEAM, seam.to_string())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    if resume {
        cmd.env(ENV_RESUME, "1");
    }
    if realloc {
        cmd.env(ENV_REALLOC, "1");
    }
    if let Some(log) = barrier_log {
        cmd.env(ENV_BARRIER_LOG, log);
    }
    let mut child = cmd.spawn().unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !reached.exists() {
        if child.try_wait().unwrap().is_some() || std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let out = child.wait_with_output().unwrap();
            panic!(
                "S7 child seam={seam} resume={resume} realloc={realloc} failed:\nstdout:\n{}\nstderr:\n{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let _ = child.kill();
    let _ = child.wait();
}

pub(super) fn spawn_s7_kill(dir: &Path, seam: u8, resume: bool, realloc: bool) {
    spawn_s7_kill_traced(dir, seam, resume, realloc, None);
}

#[test]
#[ignore = "spawned by S7/Witness3 and killed at a real physical extent-retirement seam"]
fn m4_s7_extent_release_child() {
    let dir = std::path::PathBuf::from(std::env::var_os(ENV_DIR).unwrap());
    let seam: u8 = std::env::var(ENV_SEAM).unwrap().parse().unwrap();
    let _trace_guard =
        std::env::var_os(ENV_BARRIER_LOG).map(|p| BarrierTraceScope::begin_mirrored(Path::new(&p)));
    let root = dir.join("home");
    let req = crate::workload::serial_request();
    let exec = ExecutionRequest::serial(&req);
    phys_ops::with_physical_serving(&root, &exec, |serving| {
        if std::env::var_os(ENV_REALLOC).is_some() {
            serving
                .retire_displaced_segment()
                .expect("S7 recovery settles interrupted completion");
            let replacement = vec![REALLOC_BYTE; EXTENT_PAYLOAD_BYTES];
            let appended = phys_ops::append_physical_record(serving, [0x75; 32], &replacement);
            serving.certification_publish_committed_root(); // the parent reads it from media
            let id = appended.persisted_records()[0];
            let raw = [&id.allocation_epoch()[..], &id.ordinal().to_le_bytes()[..]].concat();
            std::fs::write(dir.join("reallocated"), raw).unwrap();
            std::fs::write(dir.join("reached"), b"1").unwrap();
            loop {
                std::thread::park();
            }
        }

        if std::env::var_os(ENV_RESUME).is_none() {
            let append =
                phys_ops::append_physical_record(serving, [0x71; 32], &phys_ops::extent_payload(7));
            let orig_persisted = append.persisted_records()[0];
            let orig_route = phys_ops::published_extent_route(serving, &root, orig_persisted);
            let orig_range = s8_range(orig_route.arena, orig_route.offset, orig_route.length);
            let pre_gen = serving
                .certification_physical_residency()
                .active_arena_generation(orig_range);
            let mut gen_bytes = pre_gen.root_publication_generation().to_le_bytes().to_vec();
            gen_bytes.extend_from_slice(&pre_gen.extent_fence_seq().to_le_bytes());
            std::fs::write(dir.join("pre_crash_gen"), gen_bytes).unwrap();
            let rec = append.into_acknowledgment().record_ids().next().unwrap();
            phys_ops::rewrite_extent_record(serving, [0x72; 32], rec);
        }
        let arrived = serving.certification_arm_retirement_kill(seam);
        let dir_flag = dir.clone();
        std::thread::spawn(move || {
            while !arrived.load(std::sync::atomic::Ordering::Acquire) {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            std::fs::write(dir_flag.join("reached"), b"1").unwrap();
        });
        let res = serving.retire_displaced_segment();
        panic!("armed S7 seam {seam} unexpectedly returned: {res:?}");
    });
}

pub(super) fn read_pre_crash_gen(dir: &Path) -> ExtentAllocationGeneration {
    let raw = std::fs::read(dir.join("pre_crash_gen")).unwrap();
    let root = u64::from_le_bytes(raw[..8].try_into().unwrap());
    let seq = u64::from_le_bytes(raw[8..16].try_into().unwrap());
    if root == 0 && seq == 0 {
        ExtentAllocationGeneration::OPENED
    } else {
        ExtentAllocationGeneration::at_durable_barrier(root, seq).unwrap()
    }
}

fn find_reallocated_record(
    serving: &worth_store::physical_runtime::ServingPhysicalRuntime,
    reallocated_id: PersistedRecordIdentity,
) -> worth_store::physical_runtime::PhysicalRecordId {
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
    found.expect("reallocated g' record must survive crash + reopen")
}

fn extent_wal_records(root: &Path) -> Vec<phys_ops::WalRetirementRecord> {
    phys_ops::produced_retirement_records(root)
        .into_iter()
        .filter(|r| r.arena_range.is_some())
        .collect()
}

pub(super) fn run_s7_chained_crash_reclamation_and_reuse(backend: BackendKind, seed: u64) {
    let req = crate::workload::serial_request();
    let exec = ExecutionRequest::serial(&req);

    match backend {
        BackendKind::Memory => {
            // Memory: monotonic barrier advancement without any manual `seed_arena_generation_floor`!
            let (id, pool, _) = open_trace_staging(71);
            let r = s8_range(7, 64, 32);
            assert_eq!(
                pool.drain_writeback_fence(
                    r,
                    ArenaReuseBarrier::RetirementIncomplete,
                    s8_gen(1, 1)
                ),
                Err(WritebackFenceDrainDenial::BarrierIncomplete(
                    ArenaReuseBarrier::RetirementIncomplete
                ))
            );
            let g1 = pool
                .drain_writeback_fence(r, ArenaReuseBarrier::CompletedRetirement, s8_gen(1, 1))
                .unwrap();
            assert_eq!(g1.generation(), s8_gen(1, 1));
            let (rg, fs) = (
                g1.generation().root_publication_generation(),
                g1.generation().extent_fence_seq(),
            );
            super::trace_project::record_memory_reclaim_barriers(7, 64, 32, rg, fs);
            assert_eq!(
                pool.drain_writeback_fence(r, ArenaReuseBarrier::CompletedRetirement, s8_gen(1, 1)),
                Err(WritebackFenceDrainDenial::GenerationNotAdvanced {
                    proposed: s8_gen(1, 1),
                    active: s8_gen(1, 1)
                })
            );
            let g2 = pool
                .drain_writeback_fence(r, ArenaReuseBarrier::CompletedRetirement, s8_gen(2, 2))
                .unwrap();
            assert_eq!(g2.generation(), s8_gen(2, 2));
            let alloc = pool
                .begin_foreground_write_operation(NonZeroU64::new(4096).unwrap())
                .unwrap();
            let k = s8_key(id, 7, 64, 32);
            let dirty = pool
                .materialize_dirty_candidate(&alloc, k, |b| b.fill(0x77))
                .unwrap();
            assert_eq!(
                pool.require_arena_frame_identity(
                    k,
                    ArenaExtentFrameIdentity::new(r, ExtentAllocationGeneration::OPENED)
                ),
                Err(PhysicalResidencyDenial::StaleArenaGeneration)
            );
            super::trace_project::record_memory_stale_refusal(7, 64, 32, 0, 0);
            assert_eq!(
                pool.require_arena_frame_identity(
                    k,
                    ArenaExtentFrameIdentity::new(r, s8_gen(1, 1))
                ),
                Err(PhysicalResidencyDenial::StaleArenaGeneration)
            );
            pool.require_arena_frame_identity(k, ArenaExtentFrameIdentity::new(r, s8_gen(2, 2)))
                .unwrap();
            dirty.discard_candidate().unwrap();
        }
        BackendKind::Directory => {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().join("home");
            spawn_s7_kill(dir.path(), 1, false, false);
            let pre_crash_gen = read_pre_crash_gen(dir.path());
            let ext1 = extent_wal_records(&root);
            assert_eq!(ext1.len(), 1, "Crash 1 must leave 1 durable extent intent");
            assert_eq!(ext1[0].action, WalRetirementAction::Intent);
            let range = ext1[0].arena_range.unwrap();
            let candidate_root = ext1[0].release_roots.unwrap()[1];

            spawn_s7_kill(dir.path(), 4, true, false);
            let wal2 = extent_wal_records(&root);
            assert_eq!(
                wal2.len(),
                1,
                "Crash 2 killed BEFORE RecoverResumeReclaimComplete"
            );
            assert_eq!(phys_ops::catalog_root_generation(&root), candidate_root);

            spawn_s7_kill(dir.path(), 0, true, true);
            let wal3 = extent_wal_records(&root);
            assert_eq!(
                wal3.len(),
                2,
                "exactly 1 intent + 1 completion after resume"
            );
            assert_eq!(wal3[1].action, WalRetirementAction::Completion);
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

            // Reopen 1 after Crash 3: verify persisted `active_gen > pre_crash_gen` & reused bytes intact,
            // append another fresh extent (verifying no double-allocation), then drop uncleanly!
            let active_gen_after_r1 = phys_ops::with_physical_serving(&root, &exec, |serving| {
                let arena_range = s8_range(range[0], range[1], range[2]);
                let active_gen = serving
                    .certification_physical_residency()
                    .active_arena_generation(arena_range);
                assert!(
                    active_gen > pre_crash_gen,
                    "S7: reopened active_gen {active_gen:?} must strictly exceed actual pre_crash_gen {pre_crash_gen:?}"
                );
                let rec = find_reallocated_record(serving, reallocated_id);
                assert_eq!(
                    phys_ops::read_physical_record(serving, rec),
                    vec![REALLOC_BYTE; EXTENT_PAYLOAD_BYTES]
                );
                assert!(matches!(
                    serving.retire_displaced_segment(),
                    Ok(()) | Err(PhysicalRetirementDenial::Absent)
                ));
                let fresh = phys_ops::append_physical_record(
                    serving,
                    [0x76; 32],
                    &phys_ops::extent_payload(9),
                );
                let fresh_route =
                    phys_ops::published_extent_route(serving, &root, fresh.persisted_records()[0]);
                assert!(
                    fresh_route.arena != range[0]
                        || fresh_route.offset >= range[1] + range[2]
                        || fresh_route.offset + fresh_route.length <= range[1],
                    "S7: live g' range must never be double-allocated"
                );
                active_gen
            });

            // Reopen 2 (post-reuse crash/reopen durability check): reused-range data & generation
            // survive another reopen with zero double-free!
            phys_ops::with_physical_serving(&root, &exec, |serving| {
                let arena_range = s8_range(range[0], range[1], range[2]);
                let active_gen2 = serving
                    .certification_physical_residency()
                    .active_arena_generation(arena_range);
                assert!(active_gen2 >= active_gen_after_r1 && active_gen2 > pre_crash_gen);
                let rec2 = find_reallocated_record(serving, reallocated_id);
                assert_eq!(
                    phys_ops::read_physical_record(serving, rec2),
                    vec![REALLOC_BYTE; EXTENT_PAYLOAD_BYTES],
                    "S7: reused-range data must survive second crash + reopen intact"
                );
                let wal_after = extent_wal_records(&root);
                assert_eq!(
                    wal_after.len(),
                    2,
                    "S7: zero double-free across second reopen"
                );
            });

            let hdir = tempfile::tempdir().unwrap();
            let (budget, schema) = (
                test_budget(128 * 1024, 64 * 1024),
                test_schema(1, 0x70 ^ (seed as u8)),
            );
            let (query, origin, geom, c1) = (
                test_query(&schema),
                test_origin("main", 0x71),
                HistoricalChunkGeometry::default(),
                CommitId(701),
            );
            let rows1 = make_rows(8, &format!("s7-c1-{seed}"), 3, 32);
            let wire1 = {
                let h = open_durable_home(hdir.path(), &req);
                let s = h.historical_basis_store(budget).unwrap();
                let (comm1, _) = s
                    .retain_basis(
                        c1,
                        origin,
                        schema.clone(),
                        HistoricalBasisRetentionKind::PinLease,
                        rows1.clone(),
                        geom,
                    )
                    .unwrap();
                let mut cur = s
                    .open_historical_cursor(&exec, c1, comm1, query.clone(), &schema)
                    .unwrap();
                let w = cur
                    .next_page(&exec, 2)
                    .unwrap()
                    .checkpoint_token()
                    .encode_wire();
                drop(cur);
                s.arm_crash_cut(Some(
                    DurableHistoricalCrashCut::AfterConsolidateNewPinBeforeBind,
                ));
                assert_eq!(
                    s.consolidate_basis(c1).unwrap_err(),
                    HistoricalReadDenial::RequestStopped
                );
                drop(s);
                close_durable_home(h, &req);
                w
            };
            let h2 = open_durable_home(hdir.path(), &req);
            let s2 = h2.historical_basis_store(budget).unwrap();
            let mut cur2 = s2
                .resume_cursor_wire(&exec, &wire1, query, &schema)
                .unwrap();
            assert_eq!(drain_cursor(&mut cur2, &exec, 4), rows1[2..]);
            drop(cur2);
            drop(s2);
            close_durable_home(h2, &req);
        }
    }
}
