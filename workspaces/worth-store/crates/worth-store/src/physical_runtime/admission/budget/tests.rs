use super::*;

use crate::physical_runtime::PhysicalRuntimeAdmission;

const MIB: u64 = 1 << 20;

/// The tightest budget: every coupled inequality holds with equality.
const TIGHT: StorageBudgetConfig = StorageBudgetConfig {
    wal_segment_bytes: 2 * MIN_STORAGE_CHUNK_BYTES,
    wal_append_limit_bytes: MIN_STORAGE_CHUNK_BYTES,
    max_chunk_bytes: MIN_STORAGE_CHUNK_BYTES,
    checkpoint_trigger_wal_bytes: 2 * MIN_STORAGE_CHUNK_BYTES,
    hard_wal_backpressure_bytes: 4 * MIN_STORAGE_CHUNK_BYTES,
    frame_cache_bytes: 4 * MIN_STORAGE_CHUNK_BYTES,
};

#[test]
fn default_budget_is_admitted_and_matches_the_store_defaults() {
    let envelope = StorageBudgetEnvelope::validate(StorageBudgetConfig::default()).unwrap();
    assert_eq!(envelope, StorageBudgetEnvelope::DEFAULT);
    assert_eq!(envelope, StorageBudgetEnvelope::default());
    assert_eq!(envelope.wal_segment_bytes(), 64 * MIB);
    assert_eq!(envelope.wal_append_limit_bytes(), 32 * MIB);
    assert_eq!(envelope.max_chunk_bytes(), MIB);
    assert_eq!(envelope.checkpoint_trigger_wal_bytes(), 512 * MIB);
    assert_eq!(envelope.hard_wal_backpressure_bytes(), 1024 * MIB);
    assert_eq!(envelope.frame_cache_bytes(), 64 * MIB);
}

#[test]
fn every_inequality_admits_exact_equality() {
    let envelope = StorageBudgetEnvelope::validate(TIGHT).unwrap();
    assert_eq!(envelope.max_chunk_bytes(), MIN_STORAGE_CHUNK_BYTES);
    assert_eq!(
        envelope.wal_append_limit_bytes(),
        envelope.wal_segment_bytes() / 2
    );
    assert_eq!(
        envelope.hard_wal_backpressure_bytes(),
        envelope.checkpoint_trigger_wal_bytes() + envelope.wal_segment_bytes()
    );
    assert_eq!(envelope.frame_cache_bytes(), 4 * envelope.max_chunk_bytes());
    // An odd segment floors its half: 2 * 64 KiB + 1 still admits 64 KiB appends.
    let odd = StorageBudgetConfig {
        wal_segment_bytes: TIGHT.wal_segment_bytes + 1,
        checkpoint_trigger_wal_bytes: TIGHT.wal_segment_bytes + 1,
        hard_wal_backpressure_bytes: 2 * (TIGHT.wal_segment_bytes + 1),
        ..TIGHT
    };
    assert!(StorageBudgetEnvelope::validate(odd).is_ok());
}

#[test]
fn each_violated_inequality_is_refused_with_its_exact_denial() {
    let cases = [
        (
            StorageBudgetConfig {
                max_chunk_bytes: MIN_STORAGE_CHUNK_BYTES - 1,
                ..TIGHT
            },
            BudgetEnvelopeDenial::ChunkBelowMinimum {
                max_chunk_bytes: MIN_STORAGE_CHUNK_BYTES - 1,
                minimum: MIN_STORAGE_CHUNK_BYTES,
            },
        ),
        (
            StorageBudgetConfig {
                wal_append_limit_bytes: MIN_STORAGE_CHUNK_BYTES - 1,
                ..TIGHT
            },
            BudgetEnvelopeDenial::ChunkExceedsAppendLimit {
                max_chunk_bytes: MIN_STORAGE_CHUNK_BYTES,
                wal_append_limit_bytes: MIN_STORAGE_CHUNK_BYTES - 1,
            },
        ),
        (
            StorageBudgetConfig {
                wal_segment_bytes: TIGHT.wal_segment_bytes - 1,
                ..TIGHT
            },
            BudgetEnvelopeDenial::AppendLimitExceedsHalfSegment {
                wal_append_limit_bytes: MIN_STORAGE_CHUNK_BYTES,
                wal_segment_bytes: TIGHT.wal_segment_bytes - 1,
            },
        ),
        (
            StorageBudgetConfig {
                checkpoint_trigger_wal_bytes: TIGHT.wal_segment_bytes - 1,
                ..TIGHT
            },
            BudgetEnvelopeDenial::CheckpointTriggerBelowSegment {
                checkpoint_trigger_wal_bytes: TIGHT.wal_segment_bytes - 1,
                wal_segment_bytes: TIGHT.wal_segment_bytes,
            },
        ),
        (
            StorageBudgetConfig {
                hard_wal_backpressure_bytes: TIGHT.hard_wal_backpressure_bytes - 1,
                ..TIGHT
            },
            BudgetEnvelopeDenial::BackpressureBelowTriggerPlusSegment {
                hard_wal_backpressure_bytes: TIGHT.hard_wal_backpressure_bytes - 1,
                required: u128::from(TIGHT.hard_wal_backpressure_bytes),
            },
        ),
        (
            StorageBudgetConfig {
                frame_cache_bytes: TIGHT.frame_cache_bytes - 1,
                ..TIGHT
            },
            BudgetEnvelopeDenial::FrameCacheBelowWorkingSet {
                frame_cache_bytes: TIGHT.frame_cache_bytes - 1,
                required: u128::from(TIGHT.frame_cache_bytes),
            },
        ),
    ];
    for (config, denial) in cases {
        assert_eq!(StorageBudgetEnvelope::validate(config), Err(denial));
    }
}

#[test]
fn extreme_declarations_are_refused_without_overflow() {
    let huge = StorageBudgetConfig {
        wal_segment_bytes: u64::MAX,
        wal_append_limit_bytes: u64::MAX / 2,
        max_chunk_bytes: u64::MAX / 2,
        checkpoint_trigger_wal_bytes: u64::MAX,
        hard_wal_backpressure_bytes: u64::MAX,
        frame_cache_bytes: u64::MAX,
    };
    assert_eq!(
        StorageBudgetEnvelope::validate(huge),
        Err(BudgetEnvelopeDenial::BackpressureBelowTriggerPlusSegment {
            hard_wal_backpressure_bytes: u64::MAX,
            required: 2 * u128::from(u64::MAX),
        })
    );
    // The largest admitted budget: hard backpressure covers four segments'
    // halves, so the 4 * chunk working set can never exceed a u64.
    let quarter = u64::MAX / 4;
    let widest = StorageBudgetConfig {
        wal_segment_bytes: quarter,
        wal_append_limit_bytes: quarter / 2,
        max_chunk_bytes: quarter / 2,
        checkpoint_trigger_wal_bytes: quarter,
        hard_wal_backpressure_bytes: 2 * quarter,
        frame_cache_bytes: 2 * quarter,
    };
    let envelope = StorageBudgetEnvelope::validate(widest).unwrap();
    assert!(u128::from(envelope.hard_wal_backpressure_bytes()) <= u128::from(u64::MAX));
}

#[test]
fn invalid_budget_is_refused_at_admission_before_the_store_root_exists() {
    let root = std::env::temp_dir().join(format!(
        "worth-store-budget-refusal-{}-{}",
        std::process::id(),
        line!()
    ));
    assert!(!root.exists());
    let refused =
        PhysicalRuntimeAdmission::new(worth_execution::MonotonicClock::system(), root.clone())
            .unwrap()
            .with_storage_budget(StorageBudgetConfig {
                frame_cache_bytes: MIB,
                ..StorageBudgetConfig::DEFAULT
            });
    assert!(matches!(
        refused,
        Err(BudgetEnvelopeDenial::FrameCacheBelowWorkingSet {
            frame_cache_bytes: MIB,
            ..
        })
    ));
    assert!(
        !root.exists(),
        "budget refusal must not create the store root"
    );
}

#[test]
fn admitted_runtime_carries_the_validated_budget() {
    let root = std::env::temp_dir().join(format!(
        "worth-store-budget-admitted-{}-{}",
        std::process::id(),
        line!()
    ));
    let default = crate::physical_runtime::PhysicalStore::admit(
        PhysicalRuntimeAdmission::new(worth_execution::MonotonicClock::system(), root.clone())
            .unwrap(),
    )
    .unwrap();
    assert_eq!(default.storage_budget(), StorageBudgetEnvelope::DEFAULT);
    default.abort();
    let custom = crate::physical_runtime::PhysicalStore::admit(
        PhysicalRuntimeAdmission::new(worth_execution::MonotonicClock::system(), root.clone())
            .unwrap()
            .with_storage_budget(TIGHT)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        custom.storage_budget(),
        StorageBudgetEnvelope::validate(TIGHT).unwrap()
    );
    custom.abort();
    assert!(
        !root.exists(),
        "runtime admission performs no filesystem access"
    );
}
