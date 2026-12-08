use std::num::NonZeroU64;

use worth_execution::{CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest};
use worth_store::physical_runtime::{
    AnchoredRecordName, AnchoredRecordPublication, PhysicalMutationDeadline,
    PhysicalOperationAllocationScope, ServingPhysicalRuntime,
};

use crate::facade::{
    admit_home, readmit_relational, recover_home, FrameCacheStats, StorageBudgetConfig,
    StorageBudgetEnvelope,
};
use crate::{
    ApplicationHomeCheckpointDenial, ApplicationHomeCheckpointLimits,
    ApplicationHomeCheckpointMaintenanceDenial, ReadmittedApplicationHome,
};

const SAMPLE_BYTES: usize = 256 << 10;
const RECORDS: u8 = 20;

#[test]
fn directory_homes_admit_independent_frame_cache_capacities() {
    let smaller = read_working_set(4 << 20);
    assert!(smaller.evictions > 0);
    assert!(smaller.resident_bytes <= smaller.capacity_bytes);

    let larger = read_working_set(128 << 20);
    assert_eq!(larger.evictions, 0);
}

#[test]
fn directory_home_uses_one_wal_budget_for_durability_recovery_and_upkeep() {
    let directory = tempfile::tempdir().unwrap();
    let serial = SerialRequest::from_memory(
        SerialMemoryBudget::new(None),
        CancellationSource::new().token(),
        None,
    );
    let execution = ExecutionRequest::serial(&serial);
    let config = StorageBudgetConfig {
        wal_segment_bytes: 1 << 20,
        wal_append_limit_bytes: 512 << 10,
        max_chunk_bytes: SAMPLE_BYTES as u64,
        checkpoint_trigger_wal_bytes: 4 << 20,
        hard_wal_backpressure_bytes: 5 << 20,
        frame_cache_bytes: 4 << 20,
    };
    let budget = StorageBudgetEnvelope::validate(config).unwrap();
    let native = open_with_budget(directory.path(), budget, &execution);
    let serving = native.context.serving.clone();
    let home = crate::world_section::attach_world(native, &execution);

    let durability = serving.durability_observation();
    let segment = durability.wal_policy().segment_byte_limit().get().get();
    let trigger = durability
        .checkpoint_policy()
        .retained_wal_tail_limit()
        .get()
        .get();
    let recovery = serving
        .residency_observation()
        .admitted_policy()
        .scope_bytes(PhysicalOperationAllocationScope::Recovery);
    let hard_bound = config.hard_wal_backpressure_bytes;
    assert_eq!(segment, config.wal_segment_bytes);
    assert_eq!(trigger, config.checkpoint_trigger_wal_bytes);
    assert_eq!(
        home.storage().cache_stats().capacity_bytes,
        config.frame_cache_bytes
    );

    let max = NonZeroU64::MAX;
    let limits = ApplicationHomeCheckpointLimits::new(max, max)
        .with_maintenance_allowance(NonZeroU64::MIN, NonZeroU64::new(16 << 20).unwrap());
    let overrides = limits
        .with_wal_bytes(max)
        .with_hard_wal_backpressure_bytes(max);
    assert_eq!(overrides.effective_wal_bytes(budget), trigger);
    assert_eq!(
        overrides.effective_hard_wal_backpressure_bytes(budget),
        hard_bound
    );

    // This Home has never checkpointed, so every observed WAL byte is uncovered.
    let debt = || uncovered_wal_bytes(&serving);
    assert!(!home.inspect_checkpoint(limits, &execution).unwrap().due);
    let mut samples = 0..64;
    while debt() < segment {
        publish_sample(
            &serving,
            samples.next().expect("WAL segment threshold reached"),
        );
    }
    assert!(debt() < trigger);
    assert!(!serving.physical_retention_checkpoint_due());
    assert!(home.inspect_checkpoint(limits, &execution).unwrap().due);
    assert!(!home.inspect_checkpoint(overrides, &execution).unwrap().due);

    // One work unit cannot relieve the debt. Below the hard WAL bound
    // upkeep returns immediately, while at the bound upkeep must refuse.
    let operation = home.checkpoint_operation(limits).unwrap();
    operation.install_home_checkpoint_maintenance().unwrap();
    assert!(matches!(
        operation.automatic_checkpoint_maintenance(&execution),
        Ok(None)
    ));
    while debt() < hard_bound {
        publish_sample(
            &serving,
            samples.next().expect("WAL backpressure threshold reached"),
        );
    }
    assert!(matches!(
        operation.automatic_checkpoint_maintenance(&execution),
        Err(ApplicationHomeCheckpointDenial::Maintenance(
            ApplicationHomeCheckpointMaintenanceDenial::BackpressureExceeded
        ))
    ));

    // Once the underfunded worker has stopped, an explicit checkpoint uses
    // the caller's request and must be able to clear the same Home's WAL debt.
    operation.retire_checkpoint_maintenance().unwrap();
    assert!(home.inspect_checkpoint(limits, &execution).unwrap().due);
    operation
        .checkpoint(&execution)
        .expect("checkpoint at 5 MiB hard WAL bound");
    assert!(!home.inspect_checkpoint(limits, &execution).unwrap().due);
    assert!(recovery >= hard_bound);
}

#[test]
fn explicit_wal_trigger_defaults_to_four_times_its_size_within_home_budget() {
    let budget = StorageBudgetEnvelope::DEFAULT;
    let default = ApplicationHomeCheckpointLimits::default();
    let hard_bound = budget.hard_wal_backpressure_bytes();
    assert_eq!(
        default.effective_hard_wal_backpressure_bytes(budget),
        hard_bound
    );

    let trigger = NonZeroU64::new(1 << 20).unwrap();
    assert_eq!(
        default
            .with_wal_bytes(trigger)
            .effective_hard_wal_backpressure_bytes(budget),
        4 << 20
    );

    assert_eq!(
        default
            .with_wal_bytes(NonZeroU64::MAX)
            .effective_hard_wal_backpressure_bytes(budget),
        hard_bound
    );
}

fn uncovered_wal_bytes(serving: &ServingPhysicalRuntime) -> u64 {
    let wal = serving.record_submission().wal_observation().unwrap();
    wal.appended_bytes() + wal.reopened_bytes()
}

fn read_working_set(capacity: u64) -> FrameCacheStats {
    let directory = tempfile::tempdir().unwrap();
    let serial = SerialRequest::from_memory(
        SerialMemoryBudget::new(None),
        CancellationSource::new().token(),
        None,
    );
    let execution = ExecutionRequest::serial(&serial);
    let budget = StorageBudgetEnvelope::validate(StorageBudgetConfig {
        frame_cache_bytes: capacity,
        ..StorageBudgetConfig::DEFAULT
    })
    .unwrap();
    let home = open_with_budget(directory.path(), budget, &execution);
    let storage = home.storage();
    assert_eq!(storage.storage_budget(), budget);
    assert_eq!(storage.cache_stats().capacity_bytes, capacity);

    let serving = &home.context.serving;
    let records = serving.anchored_records().unwrap();
    for sample in 0..RECORDS {
        publish_sample(serving, sample);
    }

    read_samples(&records);
    let first = storage.cache_stats();
    assert!(first.resident_bytes <= first.capacity_bytes);
    assert!(first.misses > 0);
    let media = storage.media_counter_observer();
    let reads = media.snapshot().positioned_read_attempts();
    read_samples(&records);
    let second = storage.cache_stats();
    if capacity > u64::from(RECORDS) * SAMPLE_BYTES as u64 {
        assert!(second.hits > first.hits);
        assert_eq!(second.misses, first.misses);
        assert_eq!(media.snapshot().positioned_read_attempts(), reads);
    }
    second
}

fn open_with_budget(
    directory: &std::path::Path,
    budget: StorageBudgetEnvelope,
    execution: &ExecutionRequest<'_, '_>,
) -> ReadmittedApplicationHome {
    let request = super::program::request(directory).with_storage_budget(budget);
    let recovered = recover_home(request, execution).unwrap();
    let admitted = admit_home(recovered, execution).unwrap();
    readmit_relational(admitted, execution)
        .unwrap()
        .consume(|home| home)
}

fn publish_sample(serving: &ServingPhysicalRuntime, sample: u8) {
    serving
        .anchored_records()
        .unwrap()
        .publish(AnchoredRecordPublication::new(
            name(sample),
            0,
            vec![sample; SAMPLE_BYTES],
            crate::open::physical_admission::placement(),
            PhysicalMutationDeadline::after_milliseconds(30_000).unwrap(),
        ))
        .unwrap();
    serving.publish_committed_backlog().unwrap();
}

fn read_samples(records: &worth_store::physical_runtime::AnchoredRecords<'_>) {
    for sample in 0..RECORDS {
        let value = records
            .read(name(sample), SAMPLE_BYTES as u64)
            .unwrap()
            .unwrap();
        assert_eq!(value.bytes(), vec![sample; SAMPLE_BYTES]);
    }
}

fn name(sample: u8) -> AnchoredRecordName {
    AnchoredRecordName::new(&format!("working-set-{sample}")).unwrap()
}
