use worth_store_physical_format::{PhysicalRecordFormatDenial, STORE_FORMAT_VERSION};

use crate::physical_runtime::{
    PhysicalBindingCompactionReopenFailure, PhysicalDurabilityStateReopenFailure,
    PhysicalIdempotencyReopenFailure, PhysicalWorkRuntimeConstructionFailure,
    RecordBootstrapDenial, RecordBootstrapFailure, RecordServingRebindReason,
    ReleaseCertificateCapacityDenial, StorageBudgetMismatch,
};

use super::{
    replay_wal::WalReplay, RecoveryCheckpointReason, RecoveryFailureKind, RecoveryMediaReason,
    RecoveryPolicyDenial, RecoverySelectorReason,
};

pub(super) fn bootstrap(denial: RecordBootstrapDenial, generation: u64) -> RecoveryFailureKind {
    use RecordBootstrapDenial as Denial;
    use RecoveryCheckpointReason as Checkpoint;
    use RecoveryPolicyDenial as Policy;
    use RecoverySelectorReason as Selector;

    let checkpoint = match denial {
        Denial::Recovery(kind) => return kind,
        Denial::StorageBudgetMismatch(mismatch) => return budget(mismatch),
        Denial::RecordFamilyAbsent => return RecoveryFailureKind::StoreMissing,
        Denial::RecordFamilyAlreadyExists => return RecoveryFailureKind::StoreAlreadyExists,
        Denial::UnsupportedStoreEnvelopeVersion(found) => return unsupported(found),
        Denial::UnsupportedPhysicalRecordFormat(denial) => {
            return match denial.reason() {
                PhysicalRecordFormatDenial::UnsupportedVersion(found) => {
                    unsupported(u32::from(found))
                }
                other => RecoveryFailureKind::PolicyDenied(Policy::RecordFormatRejected(other)),
            }
        }
        Denial::ConfigurationMismatch => {
            return RecoveryFailureKind::PolicyDenied(Policy::ConfigurationMismatch)
        }
        Denial::ResidencyPolicyFormatMismatch {
            configured,
            admitted,
        } => {
            return RecoveryFailureKind::PolicyDenied(Policy::ResidencyPolicyFormatMismatch {
                configured,
                admitted,
            });
        }
        Denial::PhysicalRecordFormatMismatch(mismatch) => {
            return RecoveryFailureKind::PolicyDenied(Policy::RecordFormatMismatch(mismatch));
        }
        Denial::ReadProtectionUnavailable(denial) => {
            return RecoveryFailureKind::PolicyDenied(Policy::ReadProtection(denial));
        }
        Denial::ResidencyUnavailable(denial) => return residency(denial, generation),
        Denial::RecoveredResidencyPolicyMismatch => {
            return RecoveryFailureKind::PolicyDenied(Policy::RecoveredResidencyPolicyMismatch);
        }
        Denial::RecoveredResidencyStoreMismatch => {
            return RecoveryFailureKind::StoreIdentityMismatch
        }
        Denial::IdentityEntropyUnavailable => {
            return RecoveryFailureKind::MediaIoError {
                op: "initialize record Store",
                reason: RecoveryMediaReason::IdentityEntropyUnavailable,
            }
        }
        Denial::BackendUnavailable(failure) => {
            return RecoveryFailureKind::media("read record Store", failure)
        }
        Denial::CatalogMissing => {
            return RecoveryFailureKind::CorruptRootSelector {
                reason: Selector::CatalogMissing,
            }
        }
        Denial::CatalogDamaged => {
            return RecoveryFailureKind::CorruptRootSelector {
                reason: Selector::CatalogDamaged,
            }
        }
        Denial::AmbiguousRecordFamilyResidue => Checkpoint::AmbiguousRecordFamily,
        Denial::CurrentRootDamaged => Checkpoint::RootDamaged,
        Denial::FreeSpaceManifestDamaged => Checkpoint::FreeSpaceManifestDamaged,
        Denial::RecoveredCheckpointCustodyMismatch => Checkpoint::CheckpointCustodyMismatch,
        Denial::RecoveredCustodyResident(_) => Checkpoint::RecoveredCustodyResidentRejected,
        #[cfg(feature = "recovery-runtime-owner")]
        Denial::RecoveredHeadWitnessOwnerMismatch | Denial::RecoveredHeadWitnessPostureMismatch => {
            Checkpoint::RecoveredHeadWitnessMismatch
        }
        #[cfg(feature = "recovery-runtime-owner")]
        Denial::RecoveredWalRead(_) => Checkpoint::RecoveredWalReadRejected,
        #[cfg(feature = "recovery-runtime-owner")]
        Denial::RecoveredCheckpointRead(_)
        | Denial::RecoveredCheckpointObservationUnavailable(_) => {
            Checkpoint::RecoveredCheckpointReadRejected
        }
        #[cfg(feature = "recovery-runtime-owner")]
        Denial::RecoveredHeadRead(_) | Denial::RecoveredHeadObservationUnavailable(_) => {
            Checkpoint::RecoveredHeadReadRejected
        }
    };
    RecoveryFailureKind::CorruptCheckpointOrManifest {
        generation,
        reason: checkpoint,
    }
}

pub(super) fn unsupported(found: u32) -> RecoveryFailureKind {
    RecoveryFailureKind::UnsupportedFormatVersion {
        found,
        supported: STORE_FORMAT_VERSION,
    }
}

pub(super) fn rebind(reason: RecordServingRebindReason) -> RecoveryFailureKind {
    match reason {
        RecordServingRebindReason::StoreIdentityMismatch
        | RecordServingRebindReason::PhysicalDurabilityStoreMismatch => {
            RecoveryFailureKind::StoreIdentityMismatch
        }
        RecordServingRebindReason::PhysicalDurabilityAdmissionBasisMismatch => {
            RecoveryFailureKind::PolicyDenied(
                RecoveryPolicyDenial::DurabilityAdmissionBasisMismatch,
            )
        }
    }
}

pub(super) fn construction(
    cause: RecordBootstrapFailure,
    generation: u64,
    wal: &WalReplay,
) -> RecoveryFailureKind {
    use PhysicalWorkRuntimeConstructionFailure as Work;
    use RecoveryCheckpointReason as Checkpoint;
    use RecoveryPolicyDenial as Policy;
    let checkpoint = match cause {
        RecordBootstrapFailure::Backend(failure) => {
            return RecoveryFailureKind::media("initialize record Store", failure)
        }
        RecordBootstrapFailure::FormatEncoding => {
            return RecoveryFailureKind::MediaIoError {
                op: "initialize record Store",
                reason: RecoveryMediaReason::FormatEncoding,
            }
        }
        RecordBootstrapFailure::PublishedRootReadmission(denial) => {
            return bootstrap(denial, generation)
        }
        RecordBootstrapFailure::PublishedRootRebindRequired(reason) => return rebind(reason),
        RecordBootstrapFailure::PublishedRootStale(reason) => Checkpoint::Stale(reason),
        RecordBootstrapFailure::WorkRuntimeConstruction(failure) => match failure {
            Work::DurableWorkRequiresInspection(reason) => Checkpoint::Work(reason),
            Work::ProfileRejected(denial) => {
                return RecoveryFailureKind::PolicyDenied(Policy::WorkProfile(denial))
            }
            Work::BackendCapabilityRejected(denial) => {
                return RecoveryFailureKind::PolicyDenied(Policy::BackendCapability(denial))
            }
            Work::DurabilityStateReopenRejected(failure) => {
                return durability(failure, generation, wal)
            }
            Work::ServingCaptureCustodyReservationRejected(
                ReleaseCertificateCapacityDenial::CapacityExhausted,
            ) => {
                return RecoveryFailureKind::PolicyDenied(Policy::ReleaseCustodyCapacity);
            }
            Work::ServingCaptureCustodyReservationRejected(denial) => {
                Checkpoint::ReleaseCustody(Box::new(denial))
            }
        },
    };
    RecoveryFailureKind::CorruptCheckpointOrManifest {
        generation,
        reason: checkpoint,
    }
}

fn durability(
    failure: PhysicalDurabilityStateReopenFailure,
    generation: u64,
    wal: &WalReplay,
) -> RecoveryFailureKind {
    use PhysicalBindingCompactionReopenFailure as Compaction;
    use PhysicalDurabilityStateReopenFailure as Reopen;
    use PhysicalIdempotencyReopenFailure as Binding;
    let checkpoint = match failure {
        Reopen::Wal(failure) => return wal.failure(failure),
        Reopen::PublicationRetentionRejected => {
            return RecoveryFailureKind::PolicyDenied(
                RecoveryPolicyDenial::PublicationRetentionRejected,
            )
        }
        Reopen::RecoveredCheckpointCustodyRequired => {
            RecoveryCheckpointReason::CheckpointCustodyRequired
        }
        Reopen::Checkpoint(failure) | Reopen::Idempotency(Binding::Checkpoint(failure)) => {
            match failure {
                Compaction::ForeignStore => return RecoveryFailureKind::StoreIdentityMismatch,
                Compaction::Media(failure) => {
                    return RecoveryFailureKind::media("read checkpoint", failure)
                }
                Compaction::AllocationRejected => {
                    return RecoveryFailureKind::PolicyDenied(
                        RecoveryPolicyDenial::CheckpointAllocationRejected,
                    )
                }
                Compaction::Integrity(
                    worth_store_physical_format::integrity::PhysicalIntegrityRejection::Unsupported(
                        version,
                    ),
                ) => {
                    return unsupported(version.observed());
                }
                Compaction::ArtifactTooShort
                | Compaction::ArtifactLayoutMismatch
                | Compaction::Integrity(_)
                | Compaction::SourceIncarnationMismatch
                | Compaction::CounterOverflow => {
                    RecoveryCheckpointReason::Checkpoint(Box::new(failure))
                }
            }
        }
        Reopen::Idempotency(Binding::LiveBindingLimitExceeded { observed, cap }) => {
            return RecoveryFailureKind::ResourceLimitExceeded {
                limit: "live idempotency bindings",
                observed,
                cap,
            };
        }
        Reopen::Idempotency(Binding::PendingUnresolvedLimitExceeded { observed, cap }) => {
            return RecoveryFailureKind::ResourceLimitExceeded {
                limit: "pending unresolved mutations",
                observed,
                cap,
            };
        }
        Reopen::Idempotency(
            failure @ (Binding::CompactionRecordRejected
            | Binding::WalBindingRejected
            | Binding::NonCanonicalCompactionOrder
            | Binding::DuplicateBinding
            | Binding::LeaseIssuedAfterDurableGeneration
            | Binding::WalTailDiscontinuity
            | Binding::WalBindingConflict
            | Binding::PendingReleaseBindingMismatch
            | Binding::GroupMemberCountMismatch
            | Binding::GroupOrdinalMismatch
            | Binding::GroupMembershipMismatch
            | Binding::GroupIdentityCollision
            | Binding::CounterOverflow),
        ) => RecoveryCheckpointReason::Idempotency(Box::new(failure)),
    };
    RecoveryFailureKind::CorruptCheckpointOrManifest {
        generation,
        reason: checkpoint,
    }
}

pub(in crate::physical_runtime) fn residency(
    failure: crate::physical_runtime::record_serving::PhysicalRecordResidencyFailure,
    generation: u64,
) -> RecoveryFailureKind {
    use crate::physical_runtime::record_serving::PhysicalRecordResidencyFailureKind as Kind;
    match failure.kind() {
        Kind::StoreIdentityMismatch => RecoveryFailureKind::StoreIdentityMismatch,
        Kind::ConfigurationIncompatible | Kind::AllocationUnavailable | Kind::PhysicalPressure => {
            RecoveryFailureKind::PolicyDenied(RecoveryPolicyDenial::Residency(failure))
        }
        Kind::WritebackStateConflict
        | Kind::SettlementAuthorityMismatch
        | Kind::AllocationAuthorityMismatch
        | Kind::AllocationUseConflict
        | Kind::CaptureSessionAuthorityMismatch
        | Kind::DirtyGenerationExhausted
        | Kind::SpeculativeContractConflict
        | Kind::PublicationConflict
        | Kind::LifecycleClosed
        | Kind::FrameLoadTerminated
        | Kind::FrameLoadConflict
        | Kind::CandidateContractConflict
        | Kind::FrameIdentityConflict
        | Kind::FrameStateConflict => RecoveryFailureKind::CorruptCheckpointOrManifest {
            generation,
            reason: RecoveryCheckpointReason::Residency(failure),
        },
    }
}

fn budget(mismatch: StorageBudgetMismatch) -> RecoveryFailureKind {
    let (limit, observed, cap) = match mismatch {
        StorageBudgetMismatch::WalSegmentBytes { declared, budgeted } => {
            ("WAL segment bytes", declared, budgeted)
        }
        StorageBudgetMismatch::WalAppendLimitBytes { declared, budgeted } => {
            ("WAL append bytes", declared, budgeted)
        }
        StorageBudgetMismatch::RetainedWalTailBytes { declared, budgeted } => {
            ("retained WAL bytes", declared, budgeted)
        }
        StorageBudgetMismatch::FrameCacheBytes { declared, budgeted } => {
            ("resident frame bytes", declared, budgeted)
        }
    };
    RecoveryFailureKind::ResourceLimitExceeded {
        limit,
        observed,
        cap,
    }
}
