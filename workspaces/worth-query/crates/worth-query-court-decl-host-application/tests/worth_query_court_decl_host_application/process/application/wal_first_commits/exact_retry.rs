//! An exact retry of an acknowledged WAL-first commit (same idempotency key,
//! same payload) resolves to the original commit while it is only in the WAL
//! and the committed root, after a checkpoint publishes it, and after a crash
//! and recovery, within the key's retention of checkpoint generations. It
//! never appends a second record.
use super::{
    completed, issue_key, open, payload, payload_count, payload_of, physical_checkpoint,
    prepare_with_key,
};
use crate::media_case::with_world_serving;
use worth_execution::ExecutionRequest;
use worth_store::physical_runtime::{
    PhysicalMutationIdempotencyKey, PhysicalMutationPreparationSuccess, ServingPhysicalRuntime,
};
use worth_store_application::StoreCommitDurability;
use worth_store_physical_format::PersistedRecordIdentity;

const MATERIAL: [u8; 32] = [0x3c; 32];

/// The record an exact retry (the original key and payload) resolves to.
fn retry(
    serving: &ServingPhysicalRuntime,
    key: &PhysicalMutationIdempotencyKey,
    bytes: &[u8],
) -> PersistedRecordIdentity {
    match prepare_with_key(serving, key.clone(), bytes) {
        PhysicalMutationPreparationSuccess::Completed(original) => original.persisted_records()[0],
        PhysicalMutationPreparationSuccess::Prepared(prepared) => {
            completed(prepared.execute()).persisted_records()[0]
        }
        PhysicalMutationPreparationSuccess::ProvenNoEffect(_)
        | PhysicalMutationPreparationSuccess::Indeterminate(_) => {
            panic!("an exact retry of an acknowledged commit resolves to it")
        }
    }
}

#[test]
fn an_exact_retry_resolves_to_the_original_commit_before_and_after_checkpoint_and_recovery() {
    let dir = tempfile::tempdir().unwrap();
    let location = dir.path().join("exact-retry");
    let request = crate::workload::serial_request();
    let execution = ExecutionRequest::serial(&request);
    let durability = StoreCommitDurability::StrictFullSync;
    let bytes = payload(0x3c, 128);
    let (original, key) = {
        let home = open(&location, durability, true, &execution);
        home.home.checkpoint(&execution).expect("Home checkpoint");
        let (original, key) = with_world_serving(&home, |serving| {
            let key = issue_key(serving, MATERIAL);
            let original = match prepare_with_key(serving, key.clone(), &bytes) {
                PhysicalMutationPreparationSuccess::Prepared(prepared) => {
                    completed(prepared.execute()).persisted_records()[0]
                }
                _ => panic!("the first submission prepares"),
            };
            assert_eq!(
                retry(serving, &key, &bytes),
                original,
                "retry before checkpoint"
            );
            assert_eq!(
                payload_count(serving, &bytes),
                1,
                "one record before checkpoint"
            );
            physical_checkpoint(serving, 0x3d);
            assert_eq!(
                retry(serving, &key, &bytes),
                original,
                "retry after checkpoint"
            );
            assert_eq!(
                payload_count(serving, &bytes),
                1,
                "one record after checkpoint"
            );
            (original, key)
        });
        // Crash: no clean close.
        drop(home);
        (original, key)
    };
    let home = open(&location, durability, false, &execution);
    with_world_serving(&home, |serving| {
        assert_eq!(
            retry(serving, &key, &bytes),
            original,
            "retry after recovery"
        );
        assert_eq!(
            payload_count(serving, &bytes),
            1,
            "one record after recovery"
        );
        assert_eq!(payload_of(serving, original), Some(bytes));
    });
    crate::durable_run::world::close(home, &execution);
}
