//! Physical recovery owns the Directory's WAL before it returns a serving handoff.
use super::physical;
use std::{
    num::{NonZeroU32, NonZeroU64},
    path::Path,
    sync::Arc,
};
use worth_proof::TransitionOutcome;
use worth_store::physical_runtime::{
    AdmittedPhysicalDurabilityPolicy, CheckpointMemoryLimit,
    ConfiguredPhysicalDurabilityDeclaration, FilesystemAccessPosture, FilesystemMediaAdmission,
    GroupCommitDelay, GroupCommitLimit, IdempotencyRetentionGenerations,
    LiveIdempotencyBindingLimit, PendingUnresolvedMutationLimit, PhysicalCheckpointPolicy,
    PhysicalDurabilityAdmissionBasis, PhysicalDurabilityDeclaration, PhysicalIdempotencyPolicy,
    PhysicalRecordInitialization, PhysicalRecordOpen, PhysicalRuntimeAdmission, PhysicalStore,
    PhysicalWalPolicy, RetainedWalTailLimit, ServingPhysicalRuntime, WalSegmentByteLimit,
    WalSegmentInventoryLimit,
};
use worth_store_ordered_journal::facade::{
    OrderedJournalRegistry, RELATIONAL_BRANCH_TRANSITIONS, RELATIONAL_CANONICAL_COMMITS,
};
use worth_store_recovery_runtime::{
    PhysicalRecoveryLimitDeclaration, PhysicalRecoveryLimits, PhysicalRecoveryOpenRequest,
    PhysicalRecoveryOutcome, PhysicalRecoveryPlatformAuthority,
    PhysicalRecoveryStaticConfiguration, WorthStoreRecovery,
};

pub(super) fn initialize_store(root: &Path) -> ServingPhysicalRuntime {
    let (format, placement, access) = physical::configuration();
    let media = physical::media(root);
    let policy = admit_durability(media.physical_durability_admission_basis().unwrap());
    physical::success(
        media.initialize_record_store(
            PhysicalRecordInitialization::new(format, placement, access, policy)
                .with_journal_registry(journals()),
        ),
    )
}

pub(super) fn reopen_store(root: &Path) -> Arc<ServingPhysicalRuntime> {
    let outcome = WorthStoreRecovery::recover(recovery_request(root));
    let PhysicalRecoveryOutcome::Recovered(recovered) = outcome else {
        panic!("Directory physical recovery refused: {outcome:?}");
    };
    let handoff = recovered.into_core().into_serving_handoff().unwrap();
    let runtime = PhysicalStore::admit(
        PhysicalRuntimeAdmission::new(worth_execution::MonotonicClock::system(), root).unwrap(),
    )
    .unwrap();
    let media = handoff
        .admit_serving(
            runtime,
            FilesystemMediaAdmission::production(
                FilesystemAccessPosture::CoordinatedServiceAccount,
            ),
        )
        .into_raw();
    let TransitionOutcome::Success(media) = media else {
        panic!("recovered Directory media must reenter serving custody");
    };
    let (format, _, access) = physical::configuration();
    let policy = admit_durability(media.physical_durability_admission_basis().unwrap());
    Arc::new(physical::success(media.open_record_store(
        PhysicalRecordOpen::new(format, access, policy).with_journal_registry(journals()),
    )))
}

fn recovery_request(root: &Path) -> PhysicalRecoveryOpenRequest {
    let limits = PhysicalRecoveryLimits::admit(PhysicalRecoveryLimitDeclaration {
        selector_candidates: 4,
        checkpoint_candidates: 8,
        manifest_bytes: 16 << 20,
        manifest_entries: 4096,
        wal_segments: 8,
        wal_frames: 4096,
        wal_bytes: 64 << 20,
        redo_targets: 4096,
        redo_bytes: 64 << 20,
        distinct_pages_and_extents: 4096,
        operation_bindings: 4096,
        staging_bytes: 64 << 20,
        recovery_memory_bytes: 64 << 20,
        dirty_frames: 4096,
        concurrent_commands: 8,
        publication_effects: 64,
        cleanup_candidates: 4096,
        cleanup_bytes: 64 << 20,
        observation_bytes: 64 << 20,
    })
    .unwrap();
    let configuration =
        PhysicalRecoveryStaticConfiguration::current().with_durability_declaration(durability());
    let authority =
        PhysicalRecoveryPlatformAuthority::acquire(root.to_owned(), configuration.clone(), limits)
            .unwrap();
    let backend = authority.qualified_backend_profile().clone();
    PhysicalRecoveryOpenRequest::declare(root.to_owned(), configuration, backend, limits, authority)
}

fn admit_durability(basis: PhysicalDurabilityAdmissionBasis) -> AdmittedPhysicalDurabilityPolicy {
    let TransitionOutcome::Success(policy) = durability().admit(basis).into_raw() else {
        panic!("Directory durability policy must admit for its own medium");
    };
    policy
}

fn durability() -> ConfiguredPhysicalDurabilityDeclaration {
    let bytes = |value| NonZeroU64::new(value).unwrap();
    let count = |value| NonZeroU32::new(value).unwrap();
    PhysicalDurabilityDeclaration::builder()
        .group_commit(
            GroupCommitLimit::new(count(32)),
            GroupCommitDelay::new(bytes(1)),
        )
        .wal(PhysicalWalPolicy::segmented(
            WalSegmentByteLimit::new(bytes(16 << 20)),
            WalSegmentInventoryLimit::new(count(1024)),
        ))
        .idempotency(PhysicalIdempotencyPolicy::new(
            IdempotencyRetentionGenerations::new(bytes(4)),
            PendingUnresolvedMutationLimit::new(count(1024)),
            LiveIdempotencyBindingLimit::new(count(4096)),
        ))
        .checkpoint(PhysicalCheckpointPolicy::fuzzy(
            CheckpointMemoryLimit::new(bytes(16 << 20)),
            RetainedWalTailLimit::new(bytes(64 << 20)),
        ))
}

fn journals() -> OrderedJournalRegistry {
    OrderedJournalRegistry::declare(
        3,
        &[RELATIONAL_CANONICAL_COMMITS, RELATIONAL_BRANCH_TRANSITIONS],
        &["home.checkpoint"],
    )
    .unwrap()
}
