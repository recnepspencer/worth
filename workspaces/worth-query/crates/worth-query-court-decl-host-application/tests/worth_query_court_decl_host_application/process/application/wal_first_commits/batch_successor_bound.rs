//! A batch appended past the last record of a routing tree below its root
//! shares the tree's rightmost path. Its WAL-first admission charges that
//! path, not two blocks per record per level, so a batch whose records the
//! residency pool easily holds commits WAL-first: it replaces no root.
//! Batches that cross the tree's height boundaries and manifest
//! capacity changes still complete and survive a crash.
use super::{completed, issue_key, open, payload, read, records};
use crate::media_case::with_world_serving;
use std::collections::BTreeMap;
use worth_execution::ExecutionRequest;
use worth_proof::TransitionOutcome;
use worth_store::physical_runtime::{
    AdmittedPhysicalRecordFormat, AdmittedRecordPlacementPolicy, ManifestEntryCapacity,
    PhysicalManifestCapacityTransition, PhysicalMutationDeadline,
    PhysicalMutationPreparationSuccess, PhysicalMutationRequest, PhysicalRecordFormatDeclaration,
    PhysicalRecordPlacementPolicy, RecordAppendBatch, ServingPhysicalRuntime,
};
use worth_store_application::StoreCommitDurability;
use worth_store_physical_format::PersistedRecordIdentity;

const DURABILITY: StoreCommitDurability = StoreCommitDurability::StrictFullSync;

/// Records of one batch: two blocks per record at height 1 would exceed the
/// canonical 1,024-frame dirty ceiling on their own.
const BATCH: u32 = 700;
const RECORD_BYTES: usize = 40;
const PRESERVE: PhysicalManifestCapacityTransition =
    PhysicalManifestCapacityTransition::PreserveCurrent;

fn placement(capacity: u16) -> AdmittedRecordPlacementPolicy {
    let format = AdmittedPhysicalRecordFormat::admit(
        PhysicalRecordFormatDeclaration::builder().admit().unwrap(),
    );
    PhysicalRecordPlacementPolicy::builder()
        .manifest_capacity(ManifestEntryCapacity::new(capacity).unwrap())
        .admit(format)
        .unwrap()
}

/// The payload of record `index` of batch `batch`.
fn record(batch: u8, index: u32) -> Vec<u8> {
    let mut bytes = payload(batch, RECORD_BYTES);
    bytes[..4].copy_from_slice(&index.to_le_bytes());
    bytes
}

/// Appends batch `batch` of `count` records at manifest `capacity` and
/// returns each acknowledged identity with its payload.
fn append_batch(
    serving: &ServingPhysicalRuntime,
    batch: u8,
    count: u32,
    capacity: u16,
    transition: PhysicalManifestCapacityTransition,
) -> Vec<(PersistedRecordIdentity, Vec<u8>)> {
    let payloads: Vec<Vec<u8>> = (0..count).map(|index| record(batch, index)).collect();
    let request = PhysicalMutationRequest::platform_durable(
        issue_key(serving, [batch; 32]),
        PhysicalMutationDeadline::after_milliseconds(60_000).unwrap(),
    );
    let records = RecordAppendBatch::try_from_iter(payloads.iter().map(Vec::as_slice)).unwrap();
    let prepared = match serving
        .record_submission()
        .prepare_durable_append_with_manifest_capacity_transition(
            records,
            placement(capacity),
            transition,
            request,
        )
        .into_raw()
    {
        TransitionOutcome::Success(PhysicalMutationPreparationSuccess::Prepared(prepared)) => {
            prepared
        }
        TransitionOutcome::Success(_) => panic!("batch {batch} is fresh"),
        TransitionOutcome::Denied(denial) => panic!("batch {batch} denied: {denial:?}"),
        TransitionOutcome::Deferred(deferred) => panic!("batch {batch} deferred: {deferred:?}"),
        TransitionOutcome::Stale(stale) => panic!("batch {batch} stale: {stale:?}"),
        TransitionOutcome::RebindRequired(rebind) => panic!("batch {batch} rebind: {rebind:?}"),
        TransitionOutcome::Failed(failed) => panic!("batch {batch} failed: {failed:?}"),
    };
    let identities = completed(prepared.execute()).persisted_records().to_vec();
    assert_eq!(identities.len(), count as usize);
    identities.into_iter().zip(payloads).collect()
}

/// Every record the serving root holds, read once.
fn contents(serving: &ServingPhysicalRuntime) -> BTreeMap<PersistedRecordIdentity, Vec<u8>> {
    let reader = serving.records().unwrap();
    records(serving)
        .into_iter()
        .map(|(persisted, id)| (persisted, read(&reader, id)))
        .collect()
}

fn assert_survived(
    serving: &ServingPhysicalRuntime,
    acknowledged: &[(PersistedRecordIdentity, Vec<u8>)],
) {
    let held = contents(serving);
    for (identity, bytes) in acknowledged {
        assert_eq!(
            held.get(identity),
            Some(bytes),
            "{identity:?} survives the crash"
        );
    }
}

#[test]
fn a_batch_appended_past_a_routing_tree_below_its_root_commits_wal_first() {
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("batch-successor-bound");
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let home = open(&location, DURABILITY, true, &execution);
    // Three hundred records put the routing root at height 1 (capacity 64);
    // the checkpoint publishes them, leaving the dirty pool empty.
    let mut acknowledged =
        with_world_serving(&home, |serving| append_batch(serving, 1, 300, 64, PRESERVE));
    home.home.checkpoint(&execution).expect("Home checkpoint");
    let observer = home.home.storage().media_counter_observer();
    let before = observer.snapshot();
    acknowledged.extend(with_world_serving(&home, |serving| {
        append_batch(serving, 2, BATCH, 64, PRESERVE)
    }));
    let after = observer.snapshot();
    assert_eq!(
        after.replacements() - before.replacements(),
        0,
        "the batch commits WAL-first: no root is published for it"
    );
    // A process crash: recovery replays the batch from the WAL.
    drop(home);
    let home = open(&location, DURABILITY, false, &execution);
    with_world_serving(&home, |serving| assert_survived(serving, &acknowledged));
    crate::durable_run::world::close(home, &execution);
}

#[test]
fn batches_crossing_height_boundaries_and_capacity_changes_survive_a_crash() {
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("batch-height-boundaries");
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let home = open(&location, DURABILITY, true, &execution);
    let acknowledged = with_world_serving(&home, |serving| {
        let mut acknowledged = append_batch(serving, 1, 40, 64, PRESERVE);
        // Capacity 4 rebuilds the routing tree: never WAL-first.
        acknowledged.extend(append_batch(
            serving,
            2,
            3,
            4,
            PhysicalManifestCapacityTransition::ReconstructToRequested,
        ));
        // At capacity 4 the tree grows past 64, 256 and 1,024 records: each
        // batch either keeps the canonical height or is charged its repack.
        for (batch, count) in [(3, 30), (4, 200), (5, 1), (6, 600), (7, 150)] {
            acknowledged.extend(append_batch(serving, batch, count, 4, PRESERVE));
        }
        // The Home appends its own records at capacity 64: restore it.
        acknowledged.extend(append_batch(
            serving,
            8,
            2,
            64,
            PhysicalManifestCapacityTransition::ReconstructToRequested,
        ));
        acknowledged
    });
    drop(home);
    let home = open(&location, DURABILITY, false, &execution);
    with_world_serving(&home, |serving| assert_survived(serving, &acknowledged));
    crate::durable_run::world::close(home, &execution);
}
