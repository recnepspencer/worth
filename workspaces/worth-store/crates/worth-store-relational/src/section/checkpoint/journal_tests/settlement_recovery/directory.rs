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
    ConfiguredPhysicalDurabilityDeclaration, GroupCommitDelay, GroupCommitLimit,
    IdempotencyRetentionGenerations, LiveIdempotencyBindingLimit, PendingUnresolvedMutationLimit,
    PhysicalCheckpointPolicy, PhysicalDurabilityAdmissionBasis, PhysicalDurabilityDeclaration,
    PhysicalIdempotencyPolicy, PhysicalOpenMode, PhysicalRecordInitialization, PhysicalStore,
    PhysicalWalPolicy, RetainedWalTailLimit, ServingPhysicalRuntime, WalSegmentByteLimit,
    WalSegmentInventoryLimit,
};
use worth_store_ordered_journal::facade::{
    OrderedJournalRegistry, RELATIONAL_BRANCH_TRANSITIONS, RELATIONAL_CANONICAL_COMMITS,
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
    let (format, placement, access) = physical::configuration();
    let media = physical::media(root);
    let policy = admit_durability(media.physical_durability_admission_basis().unwrap());
    let request = PhysicalRecordInitialization::new(format, placement, access, policy)
        .with_journal_registry(journals());
    let opened = PhysicalStore::open_or_recover(media, request, PhysicalOpenMode::OpenExisting)
        .unwrap_or_else(|failure| panic!("Directory physical recovery refused: {failure:?}"));
    Arc::new(opened.runtime)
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
