//! The one physical Store profile a application home is created and recovered
//! under. Initialization and every later recovery must agree on it, so it is
//! declared once here rather than by callers.

use std::num::{NonZeroU32, NonZeroU64};

use worth_store::physical_runtime::{
    AdmittedPhysicalRecordFormat, AdmittedPhysicalRecordResidencyPolicy,
    AdmittedRecordAccessPolicy, AdmittedRecordPlacementPolicy, CheckpointMemoryLimit,
    ConfiguredPhysicalDurabilityDeclaration, GroupCommitDelay, GroupCommitLimit,
    IdempotencyRetentionGenerations, LiveIdempotencyBindingLimit, ManifestEntryCapacity,
    PendingUnresolvedMutationLimit, PhysicalCheckpointPolicy, PhysicalDurabilityDeclaration,
    PhysicalIdempotencyPolicy, PhysicalOperationAllocationScope, PhysicalRecordAccessPolicy,
    PhysicalRecordFormatDeclaration, PhysicalRecordPlacementPolicy, PhysicalRecordResidencyPolicy,
    PhysicalSpeculativeWorkKind, PhysicalWalPolicy, RecordByteLimit, RetainedWalTailLimit,
    StorageBudgetEnvelope, WalSegmentByteLimit, WalSegmentInventoryLimit,
};
#[cfg(feature = "certification-test-authority")]
mod certification;
#[cfg(feature = "certification-test-authority")]
pub use certification::ApplicationHomeCertificationProfile;

/// Retained-memory budget for the Home's free extent index. Store evacuates
/// fragmented arenas during checkpoint maintenance to keep entries reusable.
const ARENA_INDEX_BYTES: u32 = 1 << 20;

use super::{Refusal, Stage};

pub(super) struct AdmittedHomePhysicalProfile {
    pub(super) budget: StorageBudgetEnvelope,
    pub(super) access: AdmittedRecordAccessPolicy,
    pub(super) residency: AdmittedPhysicalRecordResidencyPolicy,
}

impl AdmittedHomePhysicalProfile {
    pub(super) fn admit(budget: StorageBudgetEnvelope) -> Result<Self, Refusal> {
        let budget = active_budget(budget)?;
        Ok(Self {
            budget,
            access: access(budget)?,
            residency: residency(budget)?,
        })
    }
}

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

fn active_budget(budget: StorageBudgetEnvelope) -> Result<StorageBudgetEnvelope, Refusal> {
    #[cfg(feature = "certification-test-authority")]
    if let Some(segment) = certification::wal_segment_bytes() {
        let mut config = budget.to_config();
        config.wal_segment_bytes = segment.get();
        config.wal_append_limit_bytes = config.wal_append_limit_bytes.min(segment.get() / 2);
        config.max_chunk_bytes = config.max_chunk_bytes.min(config.wal_append_limit_bytes);
        config.checkpoint_trigger_wal_bytes =
            config.checkpoint_trigger_wal_bytes.max(segment.get());
        config.hard_wal_backpressure_bytes = config.hard_wal_backpressure_bytes.max(
            config
                .checkpoint_trigger_wal_bytes
                .saturating_add(segment.get()),
        );
        return StorageBudgetEnvelope::validate(config)
            .map_err(|denial| Refusal::new(Stage::RuntimeAdmission, denial.to_string()));
    }
    Ok(budget)
}

/// The append budget applies to one physical batch. Large journal entries
/// are written in several batches before their manifest is published.
fn access(budget: StorageBudgetEnvelope) -> Result<AdmittedRecordAccessPolicy, Refusal> {
    let append_limit = u32::try_from(budget.wal_append_limit_bytes()).map_err(|_| {
        Refusal::new(
            Stage::RuntimeAdmission,
            "Home WAL append limit exceeds the physical record limit",
        )
    })?;
    PhysicalRecordAccessPolicy::builder()
        .append_byte_limit(RecordByteLimit::new(append_limit).expect("nonzero append limit"))
        .admit(record_format())
        .map_err(|denial| {
            Refusal::new(
                Stage::RuntimeAdmission,
                format!("Home record access refused: {denial:?}"),
            )
        })
}

pub(super) fn durability(budget: StorageBudgetEnvelope) -> ConfiguredPhysicalDurabilityDeclaration {
    let wal_segment_bytes = NonZeroU64::new(budget.wal_segment_bytes()).expect("nonzero");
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
            RetainedWalTailLimit::new(
                NonZeroU64::new(budget.checkpoint_trigger_wal_bytes()).expect("nonzero"),
            ),
        ))
}

/// The Home's physical memory envelope: the canonical Store envelope with
/// recovery working memory widened when the Home declares a larger WAL
/// backpressure bound. Reopen decodes the retained WAL tail inside the
/// Recovery scope, and checkpoint capture needs the canonical scope even
/// with a small WAL budget. Initialization, recovery and recovered serving
/// all bind this same policy.
fn residency(
    budget: StorageBudgetEnvelope,
) -> Result<AdmittedPhysicalRecordResidencyPolicy, Refusal> {
    use PhysicalOperationAllocationScope as Scope;
    use PhysicalSpeculativeWorkKind as Speculation;
    let bytes = |value: u64| NonZeroU64::new(value).expect("nonzero residency bytes");
    let count = |value: u32| NonZeroU32::new(value).expect("nonzero residency count");
    let canonical = AdmittedPhysicalRecordResidencyPolicy::canonical(record_format());
    let frame_cache_bytes = budget.frame_cache_bytes();
    let recovery_bytes = canonical
        .scope_bytes(Scope::Recovery)
        .max(budget.hard_wal_backpressure_bytes());
    let operation_bytes = canonical.operation_bytes().max(recovery_bytes);
    let other_pool_bytes =
        canonical.total_bytes() - canonical.resident_bytes() - canonical.operation_bytes();
    let total_bytes = other_pool_bytes
        .checked_add(frame_cache_bytes)
        .and_then(|value| value.checked_add(operation_bytes))
        .filter(|_| usize::try_from(frame_cache_bytes).is_ok())
        .ok_or_else(|| {
            Refusal::new(
                Stage::RuntimeAdmission,
                "Home storage budget exceeds the supported residency size",
            )
        })?;
    let mut policy = PhysicalRecordResidencyPolicy::builder()
        // Frames come from the coupled storage budget beside the widened recovery bytes.
        .total_bytes(bytes(total_bytes))
        .resident_bytes(bytes(frame_cache_bytes))
        .metadata_bytes(bytes(canonical.metadata_bytes()))
        .frame_entries(count(canonical.frame_entries()))
        .pinned_frames(count(canonical.pinned_frames()))
        .pin_leases(count(canonical.pin_leases()))
        .dirty_frames(count(canonical.dirty_frames()))
        .dirty_replacement_bytes(bytes(canonical.dirty_replacement_bytes()))
        .operation_bytes(bytes(operation_bytes))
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
            Scope::Recovery => recovery_bytes,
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
        .map_err(|denial| {
            Refusal::new(
                Stage::RuntimeAdmission,
                format!("Home residency refused: {denial:?}"),
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A WAL tail the Home lawfully retains (its retained tail plus the active
    /// segment) must fit what recovery declares, and the residency Recovery
    /// scope reopen decodes it in must not be narrower than that declaration.
    #[test]
    fn recovery_working_memory_covers_the_declared_retained_wal_tail() {
        let budget = StorageBudgetEnvelope::DEFAULT;
        let recovery_bytes = budget.hard_wal_backpressure_bytes();
        assert!(
            recovery_bytes >= budget.checkpoint_trigger_wal_bytes() + budget.wal_segment_bytes()
        );
        let residency = residency(budget).unwrap();
        let recovery = PhysicalOperationAllocationScope::Recovery;
        assert_eq!(residency.scope_bytes(recovery), recovery_bytes);
        assert!(residency.operation_bytes() >= recovery_bytes);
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
        assert_eq!(residency.resident_bytes(), budget.frame_cache_bytes());
    }
}
