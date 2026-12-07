//! End-to-end enforcement of an explicitly admitted [`StorageBudgetEnvelope`]
//! across `initialize_record_store` and `open_record_store`.
use std::num::{NonZeroU32, NonZeroU64};
use std::path::Path;

use worth_execution::MonotonicClock;
use worth_proof::TransitionOutcome;
use worth_store_physical_backend::FilesystemAccessPosture;

use super::{StorageBudgetConfig, StorageBudgetEnvelope, StorageBudgetMismatch};
use crate::physical_runtime::{
    AdmittedPhysicalDurabilityPolicy, AdmittedPhysicalRecordFormat,
    AdmittedPhysicalRecordResidencyPolicy, AdmittedRecordAccessPolicy, CheckpointMemoryLimit,
    FilesystemMediaAdmission, GroupCommitDelay, GroupCommitLimit, IdempotencyRetentionGenerations,
    LiveIdempotencyBindingLimit, ManifestEntryCapacity, MediaOwnedPhysicalRuntime,
    PendingUnresolvedMutationLimit, PhysicalCheckpointPolicy, PhysicalDurabilityDeclaration,
    PhysicalIdempotencyPolicy, PhysicalOperationAllocationScope, PhysicalRecordAccessPolicy,
    PhysicalRecordFormatDeclaration, PhysicalRecordInitialization, PhysicalRecordOpen,
    PhysicalRecordPlacementPolicy, PhysicalRecordResidencyPolicy, PhysicalRuntimeAdmission,
    PhysicalSpeculativeWorkKind, PhysicalStore, PhysicalWalPolicy, RecordBootstrapDenial,
    RecordByteLimit, RetainedWalTailLimit, WalSegmentByteLimit, WalSegmentInventoryLimit,
};

const MIB: u64 = 1 << 20;

const TEST_BUDGET: StorageBudgetConfig = StorageBudgetConfig {
    wal_segment_bytes: 4 * MIB,
    wal_append_limit_bytes: 2 * MIB,
    max_chunk_bytes: MIB,
    checkpoint_trigger_wal_bytes: 8 * MIB,
    hard_wal_backpressure_bytes: 16 * MIB,
    frame_cache_bytes: 64 * MIB,
};

fn admit_media(root: &Path, budget: StorageBudgetConfig) -> MediaOwnedPhysicalRuntime {
    let admission = PhysicalRuntimeAdmission::new(MonotonicClock::system(), root)
        .unwrap()
        .with_storage_budget(budget)
        .unwrap();
    let runtime = PhysicalStore::admit(admission).unwrap();
    let TransitionOutcome::Success(media) = runtime
        .try_admit_filesystem_media(FilesystemMediaAdmission::production(
            FilesystemAccessPosture::CoordinatedServiceAccount,
        ))
        .into_raw()
    else {
        panic!("filesystem media admission must succeed");
    };
    media
}

fn format() -> AdmittedPhysicalRecordFormat {
    AdmittedPhysicalRecordFormat::admit(PhysicalRecordFormatDeclaration::builder().admit().unwrap())
}

fn access_with_append_limit(limit: u32) -> AdmittedRecordAccessPolicy {
    PhysicalRecordAccessPolicy::builder()
        .append_byte_limit(RecordByteLimit::new(limit).unwrap())
        .admit(format())
        .unwrap()
}

fn durability_with(
    media: &MediaOwnedPhysicalRuntime,
    wal_segment_bytes: u64,
    retained_wal_tail_bytes: u64,
) -> AdmittedPhysicalDurabilityPolicy {
    let TransitionOutcome::Success(durability) = PhysicalDurabilityDeclaration::builder()
        .group_commit(
            GroupCommitLimit::new(NonZeroU32::new(8).unwrap()),
            GroupCommitDelay::new(NonZeroU64::new(1).unwrap()),
        )
        .wal(PhysicalWalPolicy::segmented(
            WalSegmentByteLimit::new(NonZeroU64::new(wal_segment_bytes).unwrap()),
            WalSegmentInventoryLimit::new(NonZeroU32::new(64).unwrap()),
        ))
        .idempotency(PhysicalIdempotencyPolicy::new(
            IdempotencyRetentionGenerations::new(NonZeroU64::new(4).unwrap()),
            PendingUnresolvedMutationLimit::new(NonZeroU32::new(64).unwrap()),
            LiveIdempotencyBindingLimit::new(NonZeroU32::new(256).unwrap()),
        ))
        .checkpoint(PhysicalCheckpointPolicy::fuzzy(
            CheckpointMemoryLimit::new(NonZeroU64::new(MIB).unwrap()),
            RetainedWalTailLimit::new(NonZeroU64::new(retained_wal_tail_bytes).unwrap()),
        ))
        .admit(media.physical_durability_admission_basis().unwrap())
        .into_raw()
    else {
        panic!("qualified media must admit durability policy");
    };
    durability
}

fn residency_with_resident_bytes(resident_bytes: u64) -> AdmittedPhysicalRecordResidencyPolicy {
    use PhysicalOperationAllocationScope as Scope;
    use PhysicalSpeculativeWorkKind as Speculation;
    let fmt = format();
    let canonical = AdmittedPhysicalRecordResidencyPolicy::canonical(fmt);
    let bytes = |v: u64| NonZeroU64::new(v).unwrap();
    let count = |v: u32| NonZeroU32::new(v).unwrap();
    let dirty_bytes = canonical.dirty_replacement_bytes().min(resident_bytes);
    let mut policy = PhysicalRecordResidencyPolicy::builder()
        .total_bytes(bytes(
            canonical.total_bytes() - canonical.resident_bytes() + resident_bytes,
        ))
        .resident_bytes(bytes(resident_bytes))
        .metadata_bytes(bytes(canonical.metadata_bytes()))
        .frame_entries(count(canonical.frame_entries()))
        .pinned_frames(count(canonical.pinned_frames()))
        .pin_leases(count(canonical.pin_leases()))
        .dirty_frames(count(canonical.dirty_frames()))
        .dirty_replacement_bytes(bytes(dirty_bytes))
        .operation_bytes(bytes(canonical.operation_bytes()))
        .progress_headroom_bytes(canonical.progress_headroom_bytes());
    for scope in [
        Scope::ForegroundRead,
        Scope::ForegroundWrite,
        Scope::Recovery,
        Scope::Scrub,
        Scope::Maintenance,
        Scope::Verification,
        Scope::Blob,
    ] {
        policy = policy.scope_bytes(scope, bytes(canonical.scope_bytes(scope)));
    }
    for kind in [
        Speculation::Prefetch,
        Speculation::ReadAhead,
        Speculation::WriteBehind,
    ] {
        policy = policy.speculative_frames(kind, count(canonical.speculative_frames(kind)));
    }
    policy.admit(fmt).into_result().unwrap()
}

fn mismatch_cases() -> [(u64, u32, u64, u64, StorageBudgetMismatch); 4] {
    [
        (
            2 * MIB,
            (2 * MIB) as u32,
            8 * MIB,
            64 * MIB,
            StorageBudgetMismatch::WalSegmentBytes {
                declared: 2 * MIB,
                budgeted: 4 * MIB,
            },
        ),
        (
            4 * MIB,
            (3 * MIB) as u32,
            8 * MIB,
            64 * MIB,
            StorageBudgetMismatch::WalAppendLimitBytes {
                declared: 3 * MIB,
                budgeted: 2 * MIB,
            },
        ),
        (
            4 * MIB,
            (2 * MIB) as u32,
            9 * MIB,
            64 * MIB,
            StorageBudgetMismatch::RetainedWalTailBytes {
                declared: 9 * MIB,
                budgeted: 8 * MIB,
            },
        ),
        (
            4 * MIB,
            (2 * MIB) as u32,
            8 * MIB,
            32 * MIB,
            StorageBudgetMismatch::FrameCacheBytes {
                declared: 32 * MIB,
                budgeted: 64 * MIB,
            },
        ),
    ]
}

#[test]
fn initialize_and_open_enforce_explicit_storage_budget_before_mutating_disk() {
    let dir = tempfile::tempdir().unwrap();
    let expected = StorageBudgetEnvelope::validate(TEST_BUDGET).unwrap();
    let fmt = format();
    let placement = PhysicalRecordPlacementPolicy::builder()
        .manifest_capacity(ManifestEntryCapacity::new(64).unwrap())
        .admit(fmt)
        .unwrap();

    let mut media = admit_media(dir.path(), TEST_BUDGET);
    assert_eq!(media.storage_budget(), expected);
    for (wal_seg, append, tail, cache, mismatch) in mismatch_cases() {
        let request = PhysicalRecordInitialization::new(
            fmt,
            placement,
            access_with_append_limit(append),
            durability_with(&media, wal_seg, tail),
        )
        .with_residency_policy(residency_with_resident_bytes(cache));
        let TransitionOutcome::Denied(denial) = media.initialize_record_store(request).into_raw()
        else {
            panic!("contradictory initialization policy must be denied: {mismatch:?}");
        };
        assert_eq!(
            denial.reason(),
            RecordBootstrapDenial::StorageBudgetMismatch(mismatch)
        );
        assert!(
            !dir.path().join("records").exists(),
            "budget mismatch denial must not create on-disk record-store state"
        );
        media = denial.into_runtime();
    }

    let matching_init = PhysicalRecordInitialization::new(
        fmt,
        placement,
        access_with_append_limit((2 * MIB) as u32),
        durability_with(&media, 4 * MIB, 8 * MIB),
    );
    let TransitionOutcome::Success(serving) =
        media.initialize_record_store(matching_init).into_raw()
    else {
        panic!("matching initialization policy must succeed");
    };
    assert_eq!(serving.storage_budget(), expected);
    let _ = serving.close();

    let mut reopened_media = admit_media(dir.path(), TEST_BUDGET);
    assert_eq!(reopened_media.storage_budget(), expected);
    for (wal_seg, append, tail, cache, mismatch) in mismatch_cases() {
        let request = PhysicalRecordOpen::new(
            fmt,
            access_with_append_limit(append),
            durability_with(&reopened_media, wal_seg, tail),
        )
        .with_residency_policy(residency_with_resident_bytes(cache));
        let TransitionOutcome::Denied(denial) =
            reopened_media.open_record_store(request).into_raw()
        else {
            panic!("contradictory open policy must be denied: {mismatch:?}");
        };
        assert_eq!(
            denial.reason(),
            RecordBootstrapDenial::StorageBudgetMismatch(mismatch)
        );
        reopened_media = denial.into_runtime();
    }

    let matching_open = PhysicalRecordOpen::new(
        fmt,
        access_with_append_limit((2 * MIB) as u32),
        durability_with(&reopened_media, 4 * MIB, 8 * MIB),
    );
    let TransitionOutcome::Success(reopened) =
        reopened_media.open_record_store(matching_open).into_raw()
    else {
        panic!("matching open policy must succeed");
    };
    assert_eq!(reopened.storage_budget(), expected);
    let _ = reopened.close();
}
