//! Directory-backed Store fixture for the Relational journals and member anchor.
use std::{
    num::{NonZeroU32, NonZeroU64},
    path::Path,
};
use worth_proof::TransitionOutcome;
use worth_store::physical_runtime::{
    AdmittedPhysicalDurabilityPolicy, AdmittedPhysicalRecordFormat, AdmittedRecordAccessPolicy,
    AdmittedRecordPlacementPolicy, CheckpointMemoryLimit, ConfiguredPhysicalDurabilityDeclaration,
    FilesystemAccessPosture, FilesystemMediaAdmission, GroupCommitDelay, GroupCommitLimit,
    IdempotencyRetentionGenerations, LiveIdempotencyBindingLimit, ManifestEntryCapacity,
    MediaOwnedPhysicalRuntime, PendingUnresolvedMutationLimit, PhysicalCheckpointPolicy,
    PhysicalDurabilityAdmissionBasis, PhysicalDurabilityDeclaration, PhysicalIdempotencyPolicy,
    PhysicalRecordAccessPolicy, PhysicalRecordFormatDeclaration, PhysicalRecordInitialization,
    PhysicalRecordOpen, PhysicalRecordPlacementPolicy, PhysicalRuntimeAdmission, PhysicalStore,
    PhysicalWalPolicy, RecordBootstrapDenial, RecordServingAdmissionOutcome, RetainedWalTailLimit,
    ServingPhysicalRuntime, WalSegmentByteLimit, WalSegmentInventoryLimit,
};
use worth_store_ordered_journal::facade::{
    OrderedJournalRegistry, RELATIONAL_BRANCH_TRANSITIONS, RELATIONAL_CANONICAL_COMMITS,
};

pub(crate) fn placement() -> AdmittedRecordPlacementPolicy {
    placement_for(format())
}

pub(crate) fn initialize(root: &Path) -> ServingPhysicalRuntime {
    let (media, request) = initialization(root);
    success(media.initialize_record_store(request), |denial| {
        denial.reason()
    })
}

pub(crate) fn reopen(root: &Path) -> ServingPhysicalRuntime {
    let media = media(root);
    let format = format();
    let policy = admit_durability(media.physical_durability_admission_basis().unwrap());
    let request = PhysicalRecordOpen::new(format, access_for(format), policy)
        .with_journal_registry(journals());
    success(media.open_record_store(request), |denial| denial.reason())
}

pub(crate) fn initialization(
    root: &Path,
) -> (MediaOwnedPhysicalRuntime, PhysicalRecordInitialization) {
    let media = media(root);
    let format = format();
    let policy = admit_durability(media.physical_durability_admission_basis().unwrap());
    let request = PhysicalRecordInitialization::new(
        format,
        placement_for(format),
        access_for(format),
        policy,
    )
    .with_journal_registry(journals());
    (media, request)
}

fn format() -> AdmittedPhysicalRecordFormat {
    AdmittedPhysicalRecordFormat::admit(PhysicalRecordFormatDeclaration::builder().admit().unwrap())
}

fn placement_for(format: AdmittedPhysicalRecordFormat) -> AdmittedRecordPlacementPolicy {
    PhysicalRecordPlacementPolicy::builder()
        .manifest_capacity(ManifestEntryCapacity::new(64).unwrap())
        .admit(format)
        .unwrap()
}

fn access_for(format: AdmittedPhysicalRecordFormat) -> AdmittedRecordAccessPolicy {
    PhysicalRecordAccessPolicy::builder().admit(format).unwrap()
}

fn media(root: &Path) -> MediaOwnedPhysicalRuntime {
    let clock = worth_execution::MonotonicClock::system();
    let store = PhysicalStore::admit(PhysicalRuntimeAdmission::new(clock, root).unwrap()).unwrap();
    let admission =
        FilesystemMediaAdmission::production(FilesystemAccessPosture::CoordinatedServiceAccount);
    match store.try_admit_filesystem_media(admission).into_raw() {
        TransitionOutcome::Success(media) => media,
        _ => panic!("Relational fixture media must admit"),
    }
}

fn success<Denial>(
    outcome: RecordServingAdmissionOutcome<Denial>,
    reason: impl FnOnce(Denial) -> RecordBootstrapDenial,
) -> ServingPhysicalRuntime {
    match outcome.into_raw() {
        TransitionOutcome::Success(serving) => serving,
        TransitionOutcome::Denied(denial) => {
            panic!("Record store admission denied: {:?}", reason(denial))
        }
        TransitionOutcome::Deferred(deferred) => match deferred {},
        TransitionOutcome::Stale(stale) => {
            panic!("Record store admission stale: {:?}", stale.reason())
        }
        TransitionOutcome::RebindRequired(rebind) => panic!(
            "Record store admission requires rebind: {:?}",
            rebind.reason()
        ),
        TransitionOutcome::Failed(failure) => panic!(
            "Record store admission requires inspection: {:?}",
            failure.cause()
        ),
    }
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
