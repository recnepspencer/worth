//! Shared real `ServingPhysicalRuntime` operations, on-disk extent-route &
//! retirement-WAL readers, and real process-kill retirement helpers for S6–S8
//! and Witnesses 1–3.
use std::path::{Path, PathBuf};
use worth_execution::ExecutionRequest;
use worth_proof::TransitionOutcome;
use worth_store::physical_runtime::{
    AdmittedPhysicalRecordFormat, AdmittedRecordPlacementPolicy, CompletedPhysicalCheckpoint,
    CompletedPhysicalMutation, ManifestEntryCapacity, PhysicalCheckpointDeadline,
    PhysicalCheckpointIdempotencyKey, PhysicalCheckpointOutcome, PhysicalCheckpointRequest,
    PhysicalExtentCopyPhase, PhysicalExtentCopyResolutionProgress, PhysicalMutationDeadline,
    PhysicalMutationIdempotencyMaterial, PhysicalMutationOutcome,
    PhysicalMutationPreparationSuccess, PhysicalMutationRequest, PhysicalRecordFormatDeclaration,
    PhysicalRecordId, PhysicalRecordPlacementPolicy, PhysicalRecordReader, RecordAppendBatch,
    RecordByteLimit, RecordReadLimits, ServingPhysicalRuntime,
};
use worth_store_physical_format::PersistedRecordIdentity;

pub(super) const EXTENT_PAYLOAD_BYTES: usize = 40_000;
const RETIREMENT_DOMAIN: &[u8] = b"store.physical.retirement.v2";
const FRAME_HEADER_BYTES: usize = 116;
const FRAME_FOOTER_BYTES: usize = 32;
const PAYLOAD_LENGTH_AT: usize = 44;
const BODY_BYTES: usize = 121;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ExtentRoute {
    pub arena: u64,
    pub offset: u64,
    pub length: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum WalRetirementAction {
    Intent,
    Completion,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct WalRetirementRecord {
    pub action: WalRetirementAction,
    pub arena_range: Option<[u64; 3]>,
    pub release_roots: Option<[u64; 2]>,
}

pub(super) fn extent_payload(seed_byte: u8) -> Vec<u8> {
    (0..EXTENT_PAYLOAD_BYTES)
        .map(|i| seed_byte.wrapping_add((i * 31 % 251) as u8))
        .collect()
}

pub(super) fn home_placement() -> AdmittedRecordPlacementPolicy {
    let format = AdmittedPhysicalRecordFormat::admit(
        PhysicalRecordFormatDeclaration::builder().admit().unwrap(),
    );
    PhysicalRecordPlacementPolicy::builder()
        .manifest_capacity(ManifestEntryCapacity::new(64).unwrap())
        .admit(format)
        .unwrap()
}

fn mutation_req(serving: &ServingPhysicalRuntime, material: [u8; 32]) -> PhysicalMutationRequest {
    let key = serving
        .record_submission()
        .issue_idempotency_key(PhysicalMutationIdempotencyMaterial::new(material))
        .unwrap();
    PhysicalMutationRequest::platform_durable(
        key,
        PhysicalMutationDeadline::after_milliseconds(30_000).unwrap(),
    )
}

fn finish_mutation(outcome: PhysicalMutationOutcome) -> CompletedPhysicalMutation {
    match outcome {
        PhysicalMutationOutcome::Completed(c) => c,
        PhysicalMutationOutcome::ProvenNoEffect(f) => {
            panic!("physical mutation proved no effect: {:?}", f.cause())
        }
        PhysicalMutationOutcome::Indeterminate(f) => {
            panic!("physical mutation indeterminate at {:?}", f.stage())
        }
    }
}

pub(super) fn append_physical_record(
    serving: &ServingPhysicalRuntime,
    material: [u8; 32],
    payload: &[u8],
) -> CompletedPhysicalMutation {
    let req = mutation_req(serving, material);
    let batch = RecordAppendBatch::try_from_iter([payload]).unwrap();
    let TransitionOutcome::Success(PhysicalMutationPreparationSuccess::Prepared(prep)) = serving
        .record_submission()
        .prepare_durable_append(batch, home_placement(), req)
        .into_raw()
    else {
        panic!("prepare_durable_append must succeed");
    };
    finish_mutation(prep.execute())
}

pub(super) fn rewrite_inline_segment(
    serving: &ServingPhysicalRuntime,
    material: [u8; 32],
) -> CompletedPhysicalMutation {
    let req = mutation_req(serving, material);
    let TransitionOutcome::Success(PhysicalMutationPreparationSuccess::Prepared(prep)) = serving
        .record_submission()
        .rewrite_selected_inline_segment(home_placement(), req)
        .into_raw()
    else {
        panic!("rewrite_selected_inline_segment must succeed");
    };
    finish_mutation(prep.execute())
}

pub(super) fn rewrite_extent_record(
    serving: &ServingPhysicalRuntime,
    material: [u8; 32],
    record: PhysicalRecordId,
) -> CompletedPhysicalMutation {
    let req = mutation_req(serving, material);
    let TransitionOutcome::Success(PhysicalMutationPreparationSuccess::Prepared(prep)) = serving
        .record_submission()
        .rewrite_selected_extent_record(home_placement(), req, record)
        .into_raw()
    else {
        panic!("rewrite_selected_extent_record must succeed");
    };
    finish_mutation(prep.execute())
}

pub(super) fn fuzzy_checkpoint(
    serving: &ServingPhysicalRuntime,
    key: u8,
) -> CompletedPhysicalCheckpoint {
    let req = PhysicalCheckpointRequest::fuzzy(
        PhysicalCheckpointIdempotencyKey::new([key; 32]),
        PhysicalCheckpointDeadline::after_milliseconds(30_000).unwrap(),
    );
    let TransitionOutcome::Success(handle) = serving.checkpoints().start(req).into_raw() else {
        panic!("fuzzy checkpoint must admit");
    };
    let PhysicalCheckpointOutcome::Completed(ckpt) = handle.wait() else {
        panic!("fuzzy checkpoint must complete");
    };
    ckpt
}

pub(super) fn begin_and_advance_extent_copy(
    serving: &ServingPhysicalRuntime,
    persisted: PersistedRecordIdentity,
    material: u8,
) {
    let sub = serving.record_submission();
    let req = mutation_req(serving, [material; 32]);
    let Ok(mut progress) = sub
        .certification_begin_selected_extent_copy(home_placement(), req, persisted)
        .unwrap()
    else {
        panic!("selected extent copy must admit");
    };
    for _ in 0..128 {
        if progress.phase == PhysicalExtentCopyPhase::ReadyForAdoption {
            return;
        }
        progress = sub.advance_extent_copy().unwrap();
    }
    assert_eq!(progress.phase, PhysicalExtentCopyPhase::ReadyForAdoption);
}

pub(super) fn copy_and_publish_extent(
    serving: &ServingPhysicalRuntime,
    persisted: PersistedRecordIdentity,
    material: u8,
) {
    begin_and_advance_extent_copy(serving, persisted, material);
    let sub = serving.record_submission();
    finish_mutation(sub.prepare_completed_extent_copy().unwrap().execute());
    let ck1 = fuzzy_checkpoint(serving, material.wrapping_add(1));
    assert!(matches!(
        sub.finalize_extent_copy(&ck1).unwrap(),
        PhysicalExtentCopyResolutionProgress::AwaitingCheckpoint { .. }
    ));
    let ck2 = fuzzy_checkpoint(serving, material.wrapping_add(2));
    assert_eq!(
        sub.finalize_extent_copy(&ck2).unwrap(),
        PhysicalExtentCopyResolutionProgress::Resolved
    );
}

pub(super) fn read_from_reader(reader: &PhysicalRecordReader, record: PhysicalRecordId) -> Vec<u8> {
    let mut session = reader
        .open(
            record,
            RecordReadLimits::new(RecordByteLimit::new(EXTENT_PAYLOAD_BYTES as u32).unwrap()),
        )
        .unwrap();
    let mut bytes = Vec::new();
    let mut buf = vec![0u8; 4096];
    loop {
        let n = session.read_next(&mut buf).unwrap();
        if n == 0 {
            break;
        }
        bytes.extend_from_slice(&buf[..n]);
    }
    bytes
}

pub(super) fn read_physical_record(
    serving: &ServingPhysicalRuntime,
    record: PhysicalRecordId,
) -> Vec<u8> {
    read_from_reader(&serving.records().unwrap(), record)
}

pub(super) fn dir_total_bytes(root: &Path) -> u64 {
    let Ok(rd) = std::fs::read_dir(root) else {
        return 0;
    };
    rd.flatten()
        .map(|e| {
            let p = e.path();
            if p.is_dir() {
                dir_total_bytes(&p)
            } else {
                e.metadata().map(|m| m.len()).unwrap_or(0)
            }
        })
        .sum()
}

pub(super) fn segment_bytes_and_count(root: &Path) -> (u64, usize) {
    let seg_dir = root.join("families/records/segments");
    let Ok(rd) = std::fs::read_dir(&seg_dir) else {
        return (0, 0);
    };
    let (mut total, mut count) = (0u64, 0usize);
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_file() {
            total += entry.metadata().map(|m| m.len()).unwrap_or(0);
            count += 1;
        }
    }
    (total, count)
}

pub(super) fn catalog_root_generation(root: &Path) -> u64 {
    let bytes = std::fs::read(root.join("families/records/bootstrap.catalog")).unwrap();
    u64::from_le_bytes(bytes[64..72].try_into().unwrap())
}

/// The record's extent route in the root on media, once the WAL-first
/// commits of the live `serving` are published there.
pub(super) fn published_extent_route(
    serving: &ServingPhysicalRuntime,
    root: &Path,
    record: PersistedRecordIdentity,
) -> ExtentRoute {
    serving.certification_publish_committed_root();
    current_extent_route(root, record)
}

/// The record's extent route in the root on media.
pub(super) fn current_extent_route(root: &Path, record: PersistedRecordIdentity) -> ExtentRoute {
    let u64_at = |b: &[u8], o: usize| u64::from_le_bytes(b[o..o + 8].try_into().unwrap());
    let gen_id = catalog_root_generation(root);
    let manifest = std::fs::read(root.join(format!(
        "families/records/roots/root-{gen_id:016x}.manifest"
    )))
    .unwrap();
    let mut pending = vec![manifest[96..168].to_vec()];
    let mut found = None;
    while let Some(r) = pending.pop() {
        let (g, blk) = (u64_at(&r, 0), u64_at(&r, 8));
        let bytes = std::fs::read(root.join(format!(
            "families/records/roots/root-{g:016x}-block-{blk:016x}.manifest"
        )))
        .unwrap();
        match bytes[68] {
            1 => {
                for entry in bytes[88..].as_chunks::<88>().0 {
                    if entry[..16] == record.allocation_epoch()
                        && u64_at(entry, 16) == record.ordinal()
                    {
                        assert_eq!(entry[24], 2, "expected extent route");
                        assert!(found.is_none());
                        found = Some(ExtentRoute {
                            arena: u64_at(entry, 32),
                            offset: u64_at(entry, 56),
                            length: u64_at(entry, 64),
                        });
                    }
                }
            }
            2 => pending.extend(bytes[88..].as_chunks::<72>().0.iter().map(|c| c.to_vec())),
            other => panic!("unknown root block kind {other}"),
        }
    }
    found.expect("persisted record has current extent route")
}

pub(super) fn produced_retirement_records(root: &Path) -> Vec<WalRetirementRecord> {
    fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    collect(&p, out);
                } else {
                    out.push(p);
                }
            }
        }
    }
    let mut files = Vec::new();
    collect(&root.join("families/wal"), &mut files);
    files.sort();
    let mut records = Vec::new();
    for path in files {
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let mut off = 0usize;
        while let Some(hdr) = bytes.get(off..off + FRAME_HEADER_BYTES) {
            if &hdr[..8] != b"WORTHWAL" {
                break;
            }
            let len = usize::try_from(u64::from_le_bytes(
                hdr[PAYLOAD_LENGTH_AT..PAYLOAD_LENGTH_AT + 8]
                    .try_into()
                    .unwrap(),
            ))
            .unwrap();
            let start = off + FRAME_HEADER_BYTES;
            let end = start + len;
            let Some(payload) = bytes.get(start..end) else {
                break;
            };
            if bytes.get(end..end + FRAME_FOOTER_BYTES).is_none() {
                break;
            }
            off = end + FRAME_FOOTER_BYTES;
            if payload.len() == 8 + RETIREMENT_DOMAIN.len() + BODY_BYTES
                && u64::from_le_bytes(payload[..8].try_into().unwrap())
                    == RETIREMENT_DOMAIN.len() as u64
                && &payload[8..8 + RETIREMENT_DOMAIN.len()] == RETIREMENT_DOMAIN
            {
                let body = &payload[8 + RETIREMENT_DOMAIN.len()..];
                let num = |i: usize| {
                    let s = 1 + i * 8;
                    u64::from_le_bytes(body[s..s + 8].try_into().unwrap())
                };
                let action = match body[0] {
                    1 | 3 | 5 => WalRetirementAction::Intent,
                    2 | 4 | 6 => WalRetirementAction::Completion,
                    _ => continue,
                };
                let (arena_range, release_roots) = if matches!(body[0], 3 | 4) {
                    (Some([num(4), num(5), num(6)]), Some([num(7), num(8)]))
                } else {
                    (None, None)
                };
                records.push(WalRetirementRecord {
                    action,
                    arena_range,
                    release_roots,
                });
            }
        }
    }
    records
}

pub(super) fn with_physical_serving<R>(
    root: &Path,
    exec: &ExecutionRequest<'_, '_>,
    f: impl FnOnce(&ServingPhysicalRuntime) -> R,
) -> R {
    crate::media_case::with_recovered_physical_serving(root, exec, f)
}
