//! WAL-first foreground commits on a real Directory World Home, driven
//! through its physical serving runtime: a commit is acknowledged after the
//! WAL barrier its `StoreCommitDurability` names, only checkpoint publishes
//! roots, and every acknowledged commit survives a crash.
mod batch_successor_bound;
mod collapse_failure;
mod commit_durability;
mod committed_snapshot_reader;
mod dirty_frame_ceiling;
mod durable_pins;
mod exact_retry;
mod group_commit;
mod inline_chain_recovery;
mod intermediate_reader_retention;
mod published_selection_tail;
mod seam_kill_sweep;
mod signal_settlement_lane;
mod torn_wal_tail;

use std::path::Path;
use worth_execution::ExecutionRequest;
use worth_proof::TransitionOutcome;
use worth_store::physical_runtime::{
    AdmittedPhysicalRecordFormat, AdmittedRecordPlacementPolicy, CompletedPhysicalMutation,
    ManifestEntryCapacity, PhysicalCheckpointDeadline, PhysicalCheckpointIdempotencyKey,
    PhysicalCheckpointOutcome, PhysicalCheckpointRequest, PhysicalMutationDeadline,
    PhysicalMutationIdempotencyKey, PhysicalMutationIdempotencyMaterial, PhysicalMutationOutcome,
    PhysicalMutationPreparationSuccess, PhysicalMutationRequest, PhysicalRecordFormatDeclaration,
    PhysicalRecordId, PhysicalRecordPlacementPolicy, PhysicalRecordReader, RecordAppendBatch,
    RecordByteLimit, RecordReadLimits, RecordScanOutcome, RecordScanRequest,
    ServingPhysicalRuntime,
};
use worth_store_application::StoreCommitDurability;
use worth_store_physical_format::PersistedRecordIdentity;
use worth_store_testkit_application_oracle::facade::{
    home_opening,
    world_home::{self, WorldHomeFixture},
};

const READ_LIMIT: u32 = 1 << 23;

/// Opens (or, after a crash, recovers) a Directory World Home at
/// `location` under `durability`.
pub(crate) fn open(
    location: &Path,
    durability: StoreCommitDurability,
    bootstrap: bool,
    execution: &ExecutionRequest<'_, '_>,
) -> WorldHomeFixture {
    let opening = home_opening::request(
        location,
        crate::workload::runtime_builder(crate::schema_transition::SOURCE),
    )
    .with_commit_durability(durability);
    let home = world_home::open(opening, execution)
        .unwrap_or_else(|refusal| panic!("open Directory World Home: {refusal:?}"));
    if bootstrap {
        drop(home.bootstrap_root(execution));
    }
    home
}

/// One physical checkpoint: it publishes the committed root and advances the
/// namespace checkpoint generation exactly once.
pub(super) fn physical_checkpoint(serving: &ServingPhysicalRuntime, key: u8) {
    let request = PhysicalCheckpointRequest::fuzzy(
        PhysicalCheckpointIdempotencyKey::new([key; 32]),
        PhysicalCheckpointDeadline::after_milliseconds(30_000).unwrap(),
    );
    let TransitionOutcome::Success(handle) = serving.checkpoints().start(request).into_raw() else {
        panic!("a physical checkpoint is admitted");
    };
    let PhysicalCheckpointOutcome::Completed(_) = handle.wait() else {
        panic!("a physical checkpoint completes");
    };
}

pub(crate) fn placement() -> AdmittedRecordPlacementPolicy {
    let format = AdmittedPhysicalRecordFormat::admit(
        PhysicalRecordFormatDeclaration::builder().admit().unwrap(),
    );
    PhysicalRecordPlacementPolicy::builder()
        .manifest_capacity(ManifestEntryCapacity::new(64).unwrap())
        .admit(format)
        .unwrap()
}

/// Issues an idempotency key for `material`. The key binds the checkpoint
/// generation it was issued in: an exact retry presents this same key.
pub(super) fn issue_key(
    serving: &ServingPhysicalRuntime,
    material: [u8; 32],
) -> PhysicalMutationIdempotencyKey {
    serving
        .record_submission()
        .issue_idempotency_key(PhysicalMutationIdempotencyMaterial::new(material))
        .unwrap()
}

/// Prepares one record append under a fresh key for `material`.
pub(super) fn prepare(
    serving: &ServingPhysicalRuntime,
    material: [u8; 32],
    payload: &[u8],
) -> PhysicalMutationPreparationSuccess {
    prepare_with_key(serving, issue_key(serving, material), payload)
}

/// Prepares one record append under `key`.
pub(super) fn prepare_with_key(
    serving: &ServingPhysicalRuntime,
    key: PhysicalMutationIdempotencyKey,
    payload: &[u8],
) -> PhysicalMutationPreparationSuccess {
    prepare_batch_with_key(serving, key, &[payload])
}

/// Prepares one append of every record in `payloads` under `key`.
pub(super) fn prepare_batch_with_key(
    serving: &ServingPhysicalRuntime,
    key: PhysicalMutationIdempotencyKey,
    payloads: &[&[u8]],
) -> PhysicalMutationPreparationSuccess {
    let request = PhysicalMutationRequest::platform_durable(
        key,
        PhysicalMutationDeadline::after_milliseconds(30_000).unwrap(),
    );
    let batch = RecordAppendBatch::try_from_iter(payloads).unwrap();
    match serving
        .record_submission()
        .prepare_durable_append(batch, placement(), request)
        .into_raw()
    {
        TransitionOutcome::Success(success) => success,
        TransitionOutcome::Denied(denial) => panic!("append preparation denied: {denial:?}"),
        TransitionOutcome::Deferred(deferred) => {
            panic!("append preparation deferred: {deferred:?}")
        }
        TransitionOutcome::Stale(stale) => panic!("append preparation stale: {stale:?}"),
        TransitionOutcome::RebindRequired(rebind) => {
            panic!("append preparation rebind: {rebind:?}")
        }
        TransitionOutcome::Failed(failed) => panic!("append preparation failed: {failed:?}"),
    }
}

pub(super) fn completed(outcome: PhysicalMutationOutcome) -> CompletedPhysicalMutation {
    match outcome {
        PhysicalMutationOutcome::Completed(completed) => completed,
        PhysicalMutationOutcome::ProvenNoEffect(fate) => {
            panic!(
                "append proved no effect: {:?} {:?}",
                fate.cause(),
                fate.admission_detail()
            )
        }
        PhysicalMutationOutcome::Indeterminate(fate) => {
            panic!("append became indeterminate at {:?}", fate.stage())
        }
    }
}

/// Appends one record and returns its acknowledged completion.
pub(crate) fn append(
    serving: &ServingPhysicalRuntime,
    material: [u8; 32],
    payload: &[u8],
) -> CompletedPhysicalMutation {
    match prepare(serving, material, payload) {
        PhysicalMutationPreparationSuccess::Prepared(prepared) => completed(prepared.execute()),
        _ => panic!("a fresh append prepares"),
    }
}

/// A recognizable payload of `bytes` bytes for commit `step`.
pub(crate) fn payload(step: u8, bytes: usize) -> Vec<u8> {
    (0..bytes)
        .map(|index| step.wrapping_mul(31).wrapping_add((index % 251) as u8))
        .collect()
}

pub(super) fn read(reader: &PhysicalRecordReader, record: PhysicalRecordId) -> Vec<u8> {
    try_read(reader, record).expect("the record reads within the court's limit")
}

/// The record's bytes, or `None` when the reader does not hold it within the
/// court's read limit.
pub(super) fn try_read(reader: &PhysicalRecordReader, record: PhysicalRecordId) -> Option<Vec<u8>> {
    let mut session = reader
        .open(
            record,
            RecordReadLimits::new(RecordByteLimit::new(READ_LIMIT).unwrap()),
        )
        .ok()?;
    let mut bytes = Vec::new();
    let mut buffer = vec![0u8; 4096];
    loop {
        let read = session.read_next(&mut buffer).unwrap();
        if read == 0 {
            return Some(bytes);
        }
        bytes.extend_from_slice(&buffer[..read]);
    }
}

/// Every record the serving root holds, by persisted identity.
pub(super) fn records(
    serving: &ServingPhysicalRuntime,
) -> Vec<(PersistedRecordIdentity, PhysicalRecordId)> {
    let reader = serving.records().unwrap();
    let mut scan = reader.scan(RecordScanRequest::from_start()).unwrap();
    let mut scratch = vec![0u8; 1 << 16];
    let mut found = Vec::new();
    while let RecordScanOutcome::Batch(batch) = scan.read_next_into(&mut scratch).unwrap() {
        for record in batch.records() {
            let id = record.record_id();
            let persisted =
                PersistedRecordIdentity::new(id.allocation_epoch(), id.ordinal()).unwrap();
            found.push((persisted, id));
        }
        if batch.is_complete() {
            break;
        }
    }
    found
}

/// The payload of persisted record `wanted`, if the serving root holds it.
pub(super) fn payload_of(
    serving: &ServingPhysicalRuntime,
    wanted: PersistedRecordIdentity,
) -> Option<Vec<u8>> {
    let reader = serving.records().unwrap();
    records(serving)
        .into_iter()
        .find(|(persisted, _)| *persisted == wanted)
        .map(|(_, id)| read(&reader, id))
}

/// How many records the serving root holds that carry exactly `wanted`.
pub(super) fn payload_count(serving: &ServingPhysicalRuntime, wanted: &[u8]) -> usize {
    let reader = serving.records().unwrap();
    records(serving)
        .into_iter()
        .filter(|(_, id)| try_read(&reader, *id).is_some_and(|bytes| bytes == wanted))
        .count()
}

/// `(segment, generation)` of a WAL segment file name.
fn segment_order(path: &Path) -> Option<(u64, u64)> {
    let name = path.file_name()?.to_str()?.strip_suffix(".wal")?;
    let (segment, generation) = name.strip_prefix("segment-")?.split_once("-generation-")?;
    Some((segment.parse().ok()?, generation.parse().ok()?))
}

/// The active (last) WAL segment file under the Home location.
pub(super) fn active_segment(location: &Path) -> std::path::PathBuf {
    fn collect(directory: &Path, found: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(directory).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                collect(&path, found);
            } else if segment_order(&path).is_some() {
                found.push(path);
            }
        }
    }
    let mut segments = Vec::new();
    collect(location, &mut segments);
    segments
        .into_iter()
        .max_by_key(|path| segment_order(path))
        .expect("the Home has a WAL segment")
}
