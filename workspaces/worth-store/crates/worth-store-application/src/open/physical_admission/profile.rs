//! The one physical Store profile a application home is created and recovered
//! under. Initialization and every later recovery must agree on it, so it is
//! declared once here rather than by callers.

use std::num::{NonZeroU32, NonZeroU64};

use worth_store::physical_runtime::{
    AdmittedPhysicalRecordFormat, AdmittedPhysicalRecordResidencyPolicy,
    AdmittedRecordPlacementPolicy, CheckpointMemoryLimit, ConfiguredPhysicalDurabilityDeclaration,
    GroupCommitDelay, GroupCommitLimit, IdempotencyRetentionGenerations,
    LiveIdempotencyBindingLimit, ManifestEntryCapacity, PendingUnresolvedMutationLimit,
    PhysicalCheckpointPolicy, PhysicalDurabilityDeclaration, PhysicalIdempotencyPolicy,
    PhysicalOperationAllocationScope, PhysicalRecordAccessPolicy, PhysicalRecordFormatDeclaration,
    PhysicalRecordPlacementPolicy, PhysicalRecordResidencyPolicy, PhysicalSpeculativeWorkKind,
    PhysicalWalPolicy, RecordByteLimit, RetainedWalTailLimit, StorageBudgetConfig,
    StorageBudgetEnvelope, WalSegmentByteLimit, WalSegmentInventoryLimit,
};
use worth_store_recovery_runtime::{
    PhysicalRecoveryLimitDeclaration, PhysicalRecoveryStaticConfiguration,
};

#[cfg(feature = "certification-test-authority")]
mod certification;
#[cfg(feature = "certification-test-authority")]
pub use certification::ApplicationHomeCertificationProfile;

/// The coupled storage budget every Home is created and recovered under.
/// Its WAL segment, append limit, retained tail and chunk size feed the
/// policies below, so the Home can never declare budgets that disagree.
pub(crate) const BUDGET: StorageBudgetEnvelope = StorageBudgetEnvelope::DEFAULT;
/// Bytes one WAL segment may hold before the WAL rolls to the next.
pub(crate) const WAL_SEGMENT_BYTES: u64 = BUDGET.wal_segment_bytes();
/// Bytes recovery may admit along each byte-bounded dimension.
const RECOVERY_BYTES: u64 = BUDGET.hard_wal_backpressure_bytes();
/// Retained-memory budget for the Home's free extent index. Store evacuates
/// fragmented arenas during checkpoint maintenance to keep entries reusable.
const ARENA_INDEX_BYTES: u32 = 1 << 20;
/// WAL bytes the Home retains uncheckpointed before writes meet retention
/// pressure. The window includes both the original journal redo and new
/// checkpoint members until the checkpoint publishes and retires that tail.
const RETAINED_WAL_TAIL_BYTES: u64 = BUDGET.checkpoint_trigger_wal_bytes();

pub(crate) fn record_format() -> AdmittedPhysicalRecordFormat {
    AdmittedPhysicalRecordFormat::admit(
        PhysicalRecordFormatDeclaration::builder()
            .admit()
            .expect("the default record format admits"),
    )
}

pub(crate) fn placement() -> AdmittedRecordPlacementPolicy {
    PhysicalRecordPlacementPolicy::builder()
        .manifest_capacity(ManifestEntryCapacity::new(64).expect("nonzero manifest capacity"))
        .arena_index_bytes(RecordByteLimit::new(ARENA_INDEX_BYTES).expect("nonzero arena index"))
        .admit(record_format())
        .expect("the home placement admits under the default format")
}

/// The coupled storage budget configuration active for this Home open.
pub(crate) fn budget_config() -> StorageBudgetConfig {
    #[cfg(feature = "certification-test-authority")]
    if let Some(segment) = certification::wal_segment_bytes() {
        let wal_segment_bytes = segment.get();
        let wal_append_limit_bytes = BUDGET.wal_append_limit_bytes().min(wal_segment_bytes / 2);
        let max_chunk_bytes = BUDGET.max_chunk_bytes().min(wal_append_limit_bytes);
        let checkpoint_trigger_wal_bytes =
            BUDGET.checkpoint_trigger_wal_bytes().max(wal_segment_bytes);
        let hard_wal_backpressure_bytes = BUDGET
            .hard_wal_backpressure_bytes()
            .max(checkpoint_trigger_wal_bytes.saturating_add(wal_segment_bytes));
        return StorageBudgetConfig {
            wal_segment_bytes,
            wal_append_limit_bytes,
            max_chunk_bytes,
            checkpoint_trigger_wal_bytes,
            hard_wal_backpressure_bytes,
            frame_cache_bytes: BUDGET.frame_cache_bytes(),
        };
    }
    BUDGET.to_config()
}

pub(crate) fn active_budget() -> StorageBudgetEnvelope {
    StorageBudgetEnvelope::validate(budget_config())
        .expect("the Home storage budget satisfies every coupled inequality")
}

/// The append budget applies to one physical batch. Large journal entries
/// are written in several batches before their manifest is published.
pub(crate) fn access() -> worth_store::physical_runtime::AdmittedRecordAccessPolicy {
    let append_limit = u32::try_from(active_budget().wal_append_limit_bytes())
        .expect("the Home WAL append limit fits in u32");
    PhysicalRecordAccessPolicy::builder()
        .append_byte_limit(RecordByteLimit::new(append_limit).expect("nonzero append limit"))
        .admit(record_format())
        .expect("the default access policy admits")
}

pub(crate) fn durability() -> ConfiguredPhysicalDurabilityDeclaration {
    let wal_segment_bytes = NonZeroU64::new(active_budget().wal_segment_bytes()).expect("nonzero");
    PhysicalDurabilityDeclaration::builder()
        .group_commit(
            GroupCommitLimit::new(NonZeroU32::new(32).expect("nonzero")),
            GroupCommitDelay::new(NonZeroU64::new(1).expect("nonzero")),
        )
        .wal(PhysicalWalPolicy::segmented(
            WalSegmentByteLimit::new(wal_segment_bytes),
            WalSegmentInventoryLimit::new(NonZeroU32::new(1024).expect("nonzero")),
        ))
        .idempotency(PhysicalIdempotencyPolicy::new(
            IdempotencyRetentionGenerations::new(NonZeroU64::new(4).expect("nonzero")),
            PendingUnresolvedMutationLimit::new(NonZeroU32::new(1024).expect("nonzero")),
            LiveIdempotencyBindingLimit::new(NonZeroU32::new(4096).expect("nonzero")),
        ))
        .checkpoint(PhysicalCheckpointPolicy::fuzzy(
            CheckpointMemoryLimit::new(NonZeroU64::new(64 << 20).expect("nonzero")),
            RetainedWalTailLimit::new(NonZeroU64::new(RETAINED_WAL_TAIL_BYTES).expect("nonzero")),
        ))
}

/// The Home's physical memory envelope: the canonical Store envelope with
/// recovery working memory widened to the `RECOVERY_BYTES` this profile
/// declares. Reopen decodes the retained WAL tail (an active segment plus each
/// publication member's redo) inside the Recovery scope, so a narrower scope
/// would refuse a tail the Home lawfully wrote and retained. Initialization,
/// recovery and recovered serving all bind this same policy.
pub(crate) fn residency() -> AdmittedPhysicalRecordResidencyPolicy {
    use PhysicalOperationAllocationScope as Scope;
    use PhysicalSpeculativeWorkKind as Speculation;
    let bytes = |value: u64| NonZeroU64::new(value).expect("nonzero residency bytes");
    let count = |value: u32| NonZeroU32::new(value).expect("nonzero residency count");
    let canonical = AdmittedPhysicalRecordResidencyPolicy::canonical(record_format());
    let frame_cache_bytes = BUDGET.frame_cache_bytes();
    let mut policy = PhysicalRecordResidencyPolicy::builder()
        // Frames come from the coupled storage budget beside the widened recovery bytes.
        .total_bytes(bytes(
            canonical.total_bytes() - canonical.resident_bytes() - canonical.operation_bytes()
                + frame_cache_bytes
                + RECOVERY_BYTES,
        ))
        .resident_bytes(bytes(frame_cache_bytes))
        .metadata_bytes(bytes(canonical.metadata_bytes()))
        .frame_entries(count(canonical.frame_entries()))
        .pinned_frames(count(canonical.pinned_frames()))
        .pin_leases(count(canonical.pin_leases()))
        .dirty_frames(count(canonical.dirty_frames()))
        .dirty_replacement_bytes(bytes(canonical.dirty_replacement_bytes()))
        .operation_bytes(bytes(RECOVERY_BYTES))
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
        let declared = match scope {
            Scope::Recovery => RECOVERY_BYTES,
            other => canonical.scope_bytes(other),
        };
        policy = policy.scope_bytes(scope, bytes(declared));
    }
    for kind in [
        Speculation::Prefetch,
        Speculation::ReadAhead,
        Speculation::WriteBehind,
    ] {
        policy = policy.speculative_frames(kind, count(canonical.speculative_frames(kind)));
    }
    policy
        .admit(record_format())
        .into_result()
        .expect("the Home residency widens only admitted canonical ceilings")
}

pub(crate) fn recovery_configuration() -> PhysicalRecoveryStaticConfiguration {
    PhysicalRecoveryStaticConfiguration::current()
        .with_residency_policy(residency())
        .expect("the Home residency is admitted for the Home record format")
        .with_durability_declaration(durability())
}

pub(crate) fn recovery_limits() -> PhysicalRecoveryLimitDeclaration {
    PhysicalRecoveryLimitDeclaration {
        selector_candidates: 4,
        checkpoint_candidates: 64,
        manifest_bytes: RECOVERY_BYTES,
        manifest_entries: 1 << 20,
        wal_segments: 1024,
        wal_frames: 1 << 20,
        wal_bytes: RECOVERY_BYTES,
        redo_targets: 1 << 20,
        redo_bytes: RECOVERY_BYTES,
        distinct_pages_and_extents: 1 << 20,
        operation_bindings: 1 << 20,
        staging_bytes: RECOVERY_BYTES,
        recovery_memory_bytes: RECOVERY_BYTES,
        dirty_frames: 1 << 16,
        concurrent_commands: 8,
        publication_effects: 4096,
        cleanup_candidates: 1 << 16,
        cleanup_bytes: RECOVERY_BYTES,
        observation_bytes: RECOVERY_BYTES,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A WAL tail the Home lawfully retains (its retained tail plus the active
    /// segment) must fit what recovery declares, and the residency Recovery
    /// scope reopen decodes it in must not be narrower than that declaration.
    #[test]
    fn recovery_working_memory_covers_the_declared_retained_wal_tail() {
        let limits = recovery_limits();
        assert!(limits.wal_bytes >= RETAINED_WAL_TAIL_BYTES + WAL_SEGMENT_BYTES);
        assert_eq!(limits.wal_bytes, BUDGET.hard_wal_backpressure_bytes());
        let residency = residency();
        let recovery = PhysicalOperationAllocationScope::Recovery;
        assert_eq!(
            residency.scope_bytes(recovery),
            limits.recovery_memory_bytes
        );
        assert!(residency.operation_bytes() >= limits.recovery_memory_bytes);
        assert!(
            residency.total_bytes() >= residency.operation_bytes() + residency.resident_bytes()
        );
        // Every other envelope dimension stays the canonical Store default.
        let canonical = AdmittedPhysicalRecordResidencyPolicy::canonical(record_format());
        let foreground = PhysicalOperationAllocationScope::ForegroundWrite;
        assert_eq!(
            residency.scope_bytes(foreground),
            canonical.scope_bytes(foreground)
        );
        assert_eq!(residency.dirty_frames(), canonical.dirty_frames());
        assert_eq!(residency.resident_bytes(), canonical.resident_bytes());
        assert_eq!(residency.resident_bytes(), BUDGET.frame_cache_bytes());
    }
}
