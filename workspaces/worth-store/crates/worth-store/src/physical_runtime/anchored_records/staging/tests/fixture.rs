//! A real filesystem Store home, initialized and reopened through production
//! admission, and the observations staging tests make of it.
use std::num::{NonZeroU32, NonZeroU64};
use std::path::Path;

use sha2::{Digest, Sha256};
use worth_proof::TransitionOutcome;
use worth_store_physical_backend::FilesystemAccessPosture;

use crate::physical_runtime::{
    AdmittedPhysicalDurabilityPolicy, AdmittedPhysicalRecordFormat, AdmittedRecordAccessPolicy,
    AdmittedRecordPlacementPolicy, AnchoredRecordMember, AnchoredRecordMemberLocator,
    AnchoredRecordName, AnchoredRecordPublication, CheckpointMemoryLimit, FilesystemMediaAdmission,
    GroupCommitDelay, GroupCommitLimit, IdempotencyRetentionGenerations,
    LiveIdempotencyBindingLimit, ManifestEntryCapacity, MediaOwnedPhysicalRuntime,
    PendingUnresolvedMutationLimit, PhysicalCheckpointPolicy, PhysicalDurabilityDeclaration,
    PhysicalIdempotencyPolicy, PhysicalMutationDeadline, PhysicalRecordAccessPolicy,
    PhysicalRecordFormatDeclaration, PhysicalRecordId, PhysicalRecordInitialization,
    PhysicalRecordOpen, PhysicalRecordPlacementPolicy, PhysicalRuntimeAdmission, PhysicalStore,
    PhysicalWalPolicy, RecordByteLimit, RecordReadDenial, RecordReadLimits, RetainedWalTailLimit,
    ServingPhysicalRuntime, WalSegmentByteLimit, WalSegmentInventoryLimit,
};

pub(super) const TARGET: &str = "home.checkpoint";
pub(super) const KIB: usize = 1 << 10;
const DEFAULT_LIVE_BINDINGS: u32 = 4_096;

fn configuration() -> (
    AdmittedPhysicalRecordFormat,
    AdmittedRecordPlacementPolicy,
    AdmittedRecordAccessPolicy,
) {
    let format = AdmittedPhysicalRecordFormat::admit(
        PhysicalRecordFormatDeclaration::builder().admit().unwrap(),
    );
    let placement = PhysicalRecordPlacementPolicy::builder()
        .manifest_capacity(ManifestEntryCapacity::new(64).unwrap())
        .admit(format)
        .unwrap();
    let access = PhysicalRecordAccessPolicy::builder().admit(format).unwrap();
    (format, placement, access)
}

fn media(root: &Path) -> MediaOwnedPhysicalRuntime {
    let runtime = PhysicalStore::admit(
        PhysicalRuntimeAdmission::new(worth_execution::MonotonicClock::system(), root).unwrap(),
    )
    .unwrap();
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

fn durability(
    media: &MediaOwnedPhysicalRuntime,
    wal: (u64, u64),
    live_bindings: u32,
) -> AdmittedPhysicalDurabilityPolicy {
    let TransitionOutcome::Success(policy) = PhysicalDurabilityDeclaration::builder()
        .group_commit(
            GroupCommitLimit::new(NonZeroU32::new(32).unwrap()),
            GroupCommitDelay::new(NonZeroU64::new(1).unwrap()),
        )
        .wal(PhysicalWalPolicy::segmented(
            WalSegmentByteLimit::new(NonZeroU64::new(wal.0).unwrap()),
            WalSegmentInventoryLimit::new(NonZeroU32::new(1_024).unwrap()),
        ))
        .idempotency(PhysicalIdempotencyPolicy::new(
            IdempotencyRetentionGenerations::new(NonZeroU64::new(4).unwrap()),
            PendingUnresolvedMutationLimit::new(NonZeroU32::new(1_024.min(live_bindings)).unwrap()),
            LiveIdempotencyBindingLimit::new(NonZeroU32::new(live_bindings).unwrap()),
        ))
        .checkpoint(PhysicalCheckpointPolicy::fuzzy(
            CheckpointMemoryLimit::new(NonZeroU64::new(16 << 20).unwrap()),
            RetainedWalTailLimit::new(NonZeroU64::new(wal.1).unwrap()),
        ))
        .admit(media.physical_durability_admission_basis().unwrap())
        .into_raw()
    else {
        panic!("qualified media admits the durability policy");
    };
    policy
}

pub(super) fn initialize(root: &Path) -> ServingPhysicalRuntime {
    initialize_with_wal(root, (16 << 20, 64 << 20))
}

pub(super) fn initialize_with_wal(root: &Path, wal: (u64, u64)) -> ServingPhysicalRuntime {
    initialize_with(root, wal, None, DEFAULT_LIVE_BINDINGS)
}

pub(super) fn initialize_with_binding_limit(root: &Path, limit: u32) -> ServingPhysicalRuntime {
    initialize_with(root, (16 << 20, 64 << 20), None, limit)
}

pub(super) fn initialize_with_journal(root: &Path) -> ServingPhysicalRuntime {
    use worth_store_ordered_journal::facade::{OrderedJournalName, OrderedJournalRegistry};
    let name = OrderedJournalName::relational_canonical_commits();
    let registry = OrderedJournalRegistry::declare(1, &[name.as_str()], &[]).unwrap();
    initialize_with(
        root,
        (16 << 20, 64 << 20),
        Some(registry),
        DEFAULT_LIVE_BINDINGS,
    )
}

fn initialize_with(
    root: &Path,
    wal: (u64, u64),
    registry: Option<worth_store_ordered_journal::facade::OrderedJournalRegistry>,
    live_bindings: u32,
) -> ServingPhysicalRuntime {
    let (format, placement, access) = configuration();
    let media = media(root);
    let durability = durability(&media, wal, live_bindings);
    let request = PhysicalRecordInitialization::new(format, placement, access, durability);
    let request = match registry {
        Some(registry) => request.with_journal_registry(registry),
        None => request,
    };
    let TransitionOutcome::Success(serving) = media.initialize_record_store(request).into_raw()
    else {
        panic!("record store initialization must succeed");
    };
    serving
}

/// Reopens the home after `close` through production open and recovery.
pub(super) fn reopen(root: &Path) -> ServingPhysicalRuntime {
    reopen_with_wal(root, (16 << 20, 64 << 20))
}

pub(super) fn reopen_with_wal(root: &Path, wal: (u64, u64)) -> ServingPhysicalRuntime {
    reopen_with(root, wal, DEFAULT_LIVE_BINDINGS)
}

pub(super) fn reopen_with_binding_limit(root: &Path, limit: u32) -> ServingPhysicalRuntime {
    reopen_with(root, (16 << 20, 64 << 20), limit)
}

fn reopen_with(root: &Path, wal: (u64, u64), live_bindings: u32) -> ServingPhysicalRuntime {
    let (format, _, access) = configuration();
    let media = media(root);
    let durability = durability(&media, wal, live_bindings);
    let request = PhysicalRecordOpen::new(format, access, durability);
    let TransitionOutcome::Success(serving) = media.open_record_store(request).into_raw() else {
        panic!("record store open must succeed");
    };
    serving
}

pub(super) fn placement() -> AdmittedRecordPlacementPolicy {
    configuration().1
}

pub(super) fn deadline() -> PhysicalMutationDeadline {
    PhysicalMutationDeadline::after_milliseconds(60_000).unwrap()
}

pub(super) fn target() -> AnchoredRecordName {
    AnchoredRecordName::new(TARGET).unwrap()
}

/// Deterministic, chunk-distinct content.
pub(super) fn bytes(seed: u8, length: usize) -> Vec<u8> {
    (0..length)
        .map(|at| seed.wrapping_mul(37).wrapping_add((at % 241) as u8))
        .collect()
}

/// A new isolated chunk in owned custody, keyed by its SHA-256.
pub(super) fn isolated_chunk(seed: u8, length: usize) -> AnchoredRecordMember {
    let bytes = bytes(seed, length);
    AnchoredRecordMember::NewIsolated {
        key: Sha256::digest(&bytes).into(),
        bytes,
    }
}

/// A new inline member in owned custody, keyed by its SHA-256.
pub(super) fn inline_member(seed: u8, length: usize) -> AnchoredRecordMember {
    let bytes = bytes(seed, length);
    AnchoredRecordMember::New {
        key: Sha256::digest(&bytes).into(),
        bytes,
    }
}

/// A publication of `target()` replacing `generation`.
pub(super) fn value(
    generation: u64,
    payload: &[u8],
    members: Vec<AnchoredRecordMember>,
) -> AnchoredRecordPublication {
    AnchoredRecordPublication::new(
        target(),
        generation,
        payload.to_vec(),
        placement(),
        deadline(),
    )
    .with_members(members)
}

/// Whether the home still routes the record: a released record is not found.
pub(super) fn routed(serving: &ServingPhysicalRuntime, record: PhysicalRecordId) -> bool {
    let limits = RecordReadLimits::new(RecordByteLimit::new(u32::MAX).unwrap());
    match serving.records().unwrap().open(record, limits) {
        Ok(_) => true,
        Err(error) if error.denial() == RecordReadDenial::RecordNotFound => false,
        Err(error) => panic!("unexpected record read denial {:?}", error.denial()),
    }
}

/// Every member of the current ledger value, and its frame.
pub(super) fn ledger_records(serving: &ServingPhysicalRuntime) -> Vec<AnchoredRecordMemberLocator> {
    let records = serving.anchored_records().unwrap();
    let reader = records.reader().unwrap();
    records
        .ledger(&reader)
        .unwrap()
        .map(|ledger| {
            let mut all = ledger.members().to_vec();
            all.push(ledger.frame());
            all
        })
        .unwrap_or_default()
}

/// The members of the current ledger value, without its frame.
pub(super) fn ledger_members(serving: &ServingPhysicalRuntime) -> usize {
    let records = serving.anchored_records().unwrap();
    let reader = records.reader().unwrap();
    records
        .ledger(&reader)
        .unwrap()
        .map_or(0, |ledger| ledger.members().len())
}
