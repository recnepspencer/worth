pub use super::blob_scope_admission::{
    admitted_blob_scope, admitted_blob_scope_for_replay_boundary, admitted_blob_scope_with_witness,
};

pub use {std::num::NonZeroU32, std::num::NonZeroU64, std::path::Path};

pub use worth_proof::TransitionOutcome;
pub use worth_store_physical_backend::FilesystemAccessPosture;
pub use worth_store_physical_format::require_current_store_authority;
pub use worth_store_physical_format::ROADMAP_2_REPLAY_PHYSICAL_BOUNDARY;
pub use {
    worth_foundational::aspects, worth_foundational::AspectValue,
    worth_foundational::ContractValidationInput, worth_foundational::InternedString,
    worth_foundational::ScalarAspectType,
};
pub use {
    worth_store::aspect_native::StoreAspectAuthorityInput,
    worth_store::aspect_native::StoreAspectBoundaryFact,
    worth_store::aspect_native::StoreAspectIdentity,
    worth_store::aspect_native::StorePhysicalAuthorityWitness,
    worth_store::aspect_native::StorePhysicalBoundaryWitness,
    worth_store::aspect_native::ROADMAP_2_ASPECT_NATIVE_GATE_SCOPE,
};
pub use {
    worth_store::physical_runtime::AdmittedBlobScope,
    worth_store::physical_runtime::AdmittedPhysicalDurabilityPolicy,
    worth_store::physical_runtime::AdmittedPhysicalRecordFormat,
    worth_store::physical_runtime::AdmittedRecordAccessPolicy,
    worth_store::physical_runtime::AdmittedRecordPlacementPolicy,
    worth_store::physical_runtime::CheckpointMemoryLimit,
    worth_store::physical_runtime::FilesystemMediaAdmission,
    worth_store::physical_runtime::GroupCommitDelay,
    worth_store::physical_runtime::GroupCommitLimit,
    worth_store::physical_runtime::IdempotencyRetentionGenerations,
    worth_store::physical_runtime::LiveIdempotencyBindingLimit,
    worth_store::physical_runtime::ManifestEntryCapacity,
    worth_store::physical_runtime::MediaOwnedPhysicalRuntime,
    worth_store::physical_runtime::PendingUnresolvedMutationLimit,
    worth_store::physical_runtime::PhysicalCheckpointPolicy,
    worth_store::physical_runtime::PhysicalDurabilityDeclaration,
    worth_store::physical_runtime::PhysicalDurabilityStateReopenFailure,
    worth_store::physical_runtime::PhysicalIdempotencyPolicy,
    worth_store::physical_runtime::PhysicalRecordAccessPolicy,
    worth_store::physical_runtime::PhysicalRecordFormatDeclaration,
    worth_store::physical_runtime::PhysicalRecordInitialization,
    worth_store::physical_runtime::PhysicalRecordOpen,
    worth_store::physical_runtime::PhysicalRecordPlacementPolicy,
    worth_store::physical_runtime::PhysicalRuntimeAdmission,
    worth_store::physical_runtime::PhysicalStore, worth_store::physical_runtime::PhysicalWalPolicy,
    worth_store::physical_runtime::PhysicalWorkRuntimeConstructionFailure,
    worth_store::physical_runtime::RecordBootstrapDenial,
    worth_store::physical_runtime::RecordBootstrapFailure,
    worth_store::physical_runtime::RecordServingAdmissionOutcome,
    worth_store::physical_runtime::RecordStoreInitializationDenial,
    worth_store::physical_runtime::RecordStoreOpenDenial,
    worth_store::physical_runtime::RetainedWalTailLimit,
    worth_store::physical_runtime::ServingPhysicalRuntime,
    worth_store::physical_runtime::WalSegmentByteLimit,
    worth_store::physical_runtime::WalSegmentInventoryLimit,
};

pub fn configuration() -> (
    AdmittedPhysicalRecordFormat,
    AdmittedRecordPlacementPolicy,
    AdmittedRecordAccessPolicy,
) {
    let format = worth_store::physical_runtime::AdmittedPhysicalRecordFormat::admit(
        worth_store::physical_runtime::PhysicalRecordFormatDeclaration::builder()
            .admit()
            .unwrap(),
    );
    let placement = worth_store::physical_runtime::PhysicalRecordPlacementPolicy::builder()
        .manifest_capacity(worth_store::physical_runtime::ManifestEntryCapacity::new(64).unwrap())
        .admit(format)
        .unwrap();
    let access = worth_store::physical_runtime::PhysicalRecordAccessPolicy::builder()
        .admit(format)
        .unwrap();
    (format, placement, access)
}

pub fn placement() -> AdmittedRecordPlacementPolicy {
    configuration().1
}

pub fn serving_from_initialization(root: &Path) -> ServingPhysicalRuntime {
    let (_, placement, _) = configuration();
    serving_from_initialization_with_placement(root, placement)
}

pub fn open_or_recover_with_budget(
    root: &Path,
    budget: worth_store::physical_runtime::StorageBudgetConfig,
    mode: worth_store::physical_runtime::PhysicalOpenMode,
) -> worth_store::physical_runtime::PhysicalOpenOutcome {
    let (format, placement, _) = configuration();
    let access = PhysicalRecordAccessPolicy::builder()
        .append_byte_limit(
            worth_store::physical_runtime::RecordByteLimit::new(
                u32::try_from(budget.wal_append_limit_bytes).unwrap(),
            )
            .unwrap(),
        )
        .admit(format)
        .unwrap();
    let media = media_with_budget(root, budget);
    let durability = durability_with_limits(
        &media,
        budget.wal_segment_bytes,
        budget.checkpoint_trigger_wal_bytes,
    );
    let request = PhysicalRecordInitialization::new(format, placement, access, durability)
        .with_residency_policy(residency_with_cache(format, budget.frame_cache_bytes));
    media.open_or_recover(request, mode).unwrap()
}

fn residency_with_cache(
    format: AdmittedPhysicalRecordFormat,
    cache_bytes: u64,
) -> worth_store::physical_runtime::AdmittedPhysicalRecordResidencyPolicy {
    use worth_store::physical_runtime::{
        AdmittedPhysicalRecordResidencyPolicy, PhysicalOperationAllocationScope as Scope,
        PhysicalRecordResidencyPolicy, PhysicalSpeculativeWorkKind as Speculation,
    };
    let canonical = AdmittedPhysicalRecordResidencyPolicy::canonical(format);
    let bytes = |value| NonZeroU64::new(value).unwrap();
    let frames = |value| NonZeroU32::new(value).unwrap();
    let mut policy = PhysicalRecordResidencyPolicy::builder()
        .total_bytes(bytes(
            canonical.total_bytes() - canonical.resident_bytes() + cache_bytes,
        ))
        .resident_bytes(bytes(cache_bytes))
        .metadata_bytes(bytes(canonical.metadata_bytes()))
        .frame_entries(frames(canonical.frame_entries()))
        .pinned_frames(frames(canonical.pinned_frames()))
        .pin_leases(frames(canonical.pin_leases()))
        .dirty_frames(frames(canonical.dirty_frames()))
        .dirty_replacement_bytes(bytes(canonical.dirty_replacement_bytes().min(cache_bytes)))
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
        policy = policy.speculative_frames(kind, frames(canonical.speculative_frames(kind)));
    }
    policy.admit(format).into_result().unwrap()
}

pub fn serving_from_initialization_with_placement(
    root: &Path,
    placement: AdmittedRecordPlacementPolicy,
) -> ServingPhysicalRuntime {
    serving_from_initialization_with_placement_and_tail(root, placement, 64 * 1024 * 1024)
}

pub fn serving_from_initialization_with_format_and_placement(
    root: &Path,
    format: AdmittedPhysicalRecordFormat,
    placement: AdmittedRecordPlacementPolicy,
) -> ServingPhysicalRuntime {
    let media = media(root);
    let access = worth_store::physical_runtime::PhysicalRecordAccessPolicy::builder()
        .admit(format)
        .unwrap();
    let durability = durability(&media);
    success(media.initialize_record_store(
        worth_store::physical_runtime::PhysicalRecordInitialization::new(
            format, placement, access, durability,
        ),
    ))
}

pub fn serving_from_initialization_with_placement_and_tail(
    root: &Path,
    placement: AdmittedRecordPlacementPolicy,
    retained_wal_tail_bytes: u64,
) -> ServingPhysicalRuntime {
    let (format, _, access) = configuration();
    let media = media(root);
    let durability = durability_with_limits(&media, 16 * 1024 * 1024, retained_wal_tail_bytes);
    success(media.initialize_record_store(
        worth_store::physical_runtime::PhysicalRecordInitialization::new(
            format, placement, access, durability,
        ),
    ))
}

pub fn serving_from_initialization_with_wal_segment_bytes(
    root: &Path,
    segment_bytes: u64,
) -> ServingPhysicalRuntime {
    let (format, placement, access) = configuration();
    let media = media(root);
    let durability = durability_with_wal_segment_bytes(&media, segment_bytes);
    success(media.initialize_record_store(
        worth_store::physical_runtime::PhysicalRecordInitialization::new(
            format, placement, access, durability,
        ),
    ))
}

pub fn serving_from_open(root: &Path) -> ServingPhysicalRuntime {
    let (format, _, access) = configuration();
    let media = media(root);
    let durability = durability(&media);
    success(
        media.open_record_store(worth_store::physical_runtime::PhysicalRecordOpen::new(
            format, access, durability,
        )),
    )
}

pub fn assert_released_open_requires_recovered_custody(
    root: &Path,
    format: AdmittedPhysicalRecordFormat,
) {
    let media = media(root);
    let access = worth_store::physical_runtime::PhysicalRecordAccessPolicy::builder()
        .admit(format)
        .unwrap();
    let durability = durability(&media);
    let worth_proof::TransitionOutcome::Denied(denial) = media
        .open_record_store(worth_store::physical_runtime::PhysicalRecordOpen::new(
            format, access, durability,
        ))
        .into_raw()
    else {
        panic!("selected release-head root must deny Serving without C8 custody")
    };
    assert_eq!(
        denial.reason(),
        worth_store::physical_runtime::RecordBootstrapDenial::RecoveredCheckpointCustodyMismatch
    );
    denial.into_runtime().close();
}

/// A tier-anchored root whose retained WAL refuses its verified tier custody
/// fails ordinary durability reopen before Serving: only C8 may hand it off.
pub fn assert_anchored_open_requires_recovered_custody(root: &Path) {
    let (format, _, access) = configuration();
    let media = media(root);
    let durability = durability(&media);
    let worth_proof::TransitionOutcome::Failed(inspection) = media
        .open_record_store(worth_store::physical_runtime::PhysicalRecordOpen::new(
            format, access, durability,
        ))
        .into_raw()
    else {
        panic!("an anchored root without admissible clean custody must not serve")
    };
    let cause = inspection.cause();
    assert!(
        matches!(
            cause,
            worth_store::physical_runtime::RecordBootstrapFailure::WorkRuntimeConstruction(
                worth_store::physical_runtime::PhysicalWorkRuntimeConstructionFailure::DurabilityStateReopenRejected(
                    worth_store::physical_runtime::PhysicalDurabilityStateReopenFailure::RecoveredCheckpointCustodyRequired
                )
            )
        ),
        "unexpected reopen cause: {cause:?}"
    );
}

pub fn serving_from_open_with_retained_wal_tail(
    root: &Path,
    retained_wal_tail_bytes: u64,
) -> ServingPhysicalRuntime {
    let (format, _, access) = configuration();
    let media = media(root);
    let durability = durability_with_limits(&media, 16 * 1024 * 1024, retained_wal_tail_bytes);
    success(
        media.open_record_store(worth_store::physical_runtime::PhysicalRecordOpen::new(
            format, access, durability,
        )),
    )
}

pub fn serving_from_open_with_wal_segment_bytes(
    root: &Path,
    segment_bytes: u64,
) -> ServingPhysicalRuntime {
    let (format, _, access) = configuration();
    let media = media(root);
    let durability = durability_with_wal_segment_bytes(&media, segment_bytes);
    success(
        media.open_record_store(worth_store::physical_runtime::PhysicalRecordOpen::new(
            format, access, durability,
        )),
    )
}

pub fn media(root: &Path) -> MediaOwnedPhysicalRuntime {
    admit_media(
        PhysicalRuntimeAdmission::new(worth_execution::MonotonicClock::system(), root).unwrap(),
    )
}

fn media_with_budget(
    root: &Path,
    budget: worth_store::physical_runtime::StorageBudgetConfig,
) -> MediaOwnedPhysicalRuntime {
    admit_media(
        worth_store::physical_runtime::PhysicalRuntimeAdmission::new(
            worth_execution::MonotonicClock::system(),
            root,
        )
        .unwrap()
        .with_storage_budget(budget)
        .unwrap(),
    )
}

fn admit_media(admission: PhysicalRuntimeAdmission) -> MediaOwnedPhysicalRuntime {
    let runtime = PhysicalStore::admit(admission).unwrap();
    match runtime
        .try_admit_filesystem_media(
            worth_store::physical_runtime::FilesystemMediaAdmission::production(
                worth_store_physical_backend::FilesystemAccessPosture::CoordinatedServiceAccount,
            ),
        )
        .into_raw()
    {
        worth_proof::TransitionOutcome::Success(media) => media,
        _ => panic!("blob journey media must admit"),
    }
}

pub trait BootstrapDenialReason {
    fn reason(&self) -> RecordBootstrapDenial;
}

impl BootstrapDenialReason for RecordStoreInitializationDenial {
    fn reason(&self) -> RecordBootstrapDenial {
        self.reason()
    }
}

impl BootstrapDenialReason for RecordStoreOpenDenial {
    fn reason(&self) -> RecordBootstrapDenial {
        self.reason()
    }
}

pub fn success<Denial>(outcome: RecordServingAdmissionOutcome<Denial>) -> ServingPhysicalRuntime
where
    Denial: BootstrapDenialReason,
{
    match outcome.into_raw() {
        worth_proof::TransitionOutcome::Success(serving) => serving,
        worth_proof::TransitionOutcome::Denied(denial) => {
            panic!("blob journey bootstrap denied: {:?}", denial.reason())
        }
        worth_proof::TransitionOutcome::Deferred(deferred) => match deferred {},
        worth_proof::TransitionOutcome::Stale(stale) => {
            panic!("blob journey bootstrap stale: {:?}", stale.reason())
        }
        worth_proof::TransitionOutcome::RebindRequired(rebind) => {
            panic!(
                "blob journey bootstrap rebind required: {:?}",
                rebind.reason()
            )
        }
        worth_proof::TransitionOutcome::Failed(inspection) => {
            panic!(
                "blob journey bootstrap inspection required: {:?}",
                inspection.cause()
            )
        }
    }
}

#[path = "declarations/durability_policy.rs"]
mod durability_policy;
pub use durability_policy::*;
