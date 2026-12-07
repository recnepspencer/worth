use worth_store_physical_format::{PhysicalRecordFormatDenial, STORE_FORMAT_VERSION};

use crate::physical_runtime::{
    PhysicalDurabilityStateReopenFailure, PhysicalWorkRuntimeConstructionFailure,
    RecordBootstrapDenial, RecordBootstrapFailure, RecordServingRebindReason,
    StorageBudgetMismatch,
};

use super::{replay_wal::WalReplay, RecoveryFailureKind, RecoveryReportEnvelope};

pub(super) fn bootstrap(denial: RecordBootstrapDenial, generation: u64) -> RecoveryFailureKind {
    match denial {
        RecordBootstrapDenial::Recovery(kind) => kind,
        RecordBootstrapDenial::StorageBudgetMismatch(mismatch) => budget(mismatch),
        RecordBootstrapDenial::RecordFamilyAbsent => RecoveryFailureKind::StoreMissing,
        RecordBootstrapDenial::RecordFamilyAlreadyExists => RecoveryFailureKind::StoreAlreadyExists,
        RecordBootstrapDenial::UnsupportedPhysicalRecordFormat(denial)
            if let PhysicalRecordFormatDenial::UnsupportedVersion(found) = denial.reason() =>
        {
            RecoveryFailureKind::UnsupportedFormatVersion {
                found: u32::from(found),
                supported: STORE_FORMAT_VERSION,
            }
        }
        RecordBootstrapDenial::CatalogMissing | RecordBootstrapDenial::CatalogDamaged => {
            RecoveryFailureKind::CorruptRootSelector {
                detail: format!("{denial:?}"),
            }
        }
        RecordBootstrapDenial::BackendUnavailable(failure) => RecoveryFailureKind::MediaIoError {
            op: "read record Store",
            detail: format!("{failure:?}"),
        },
        _ => RecoveryFailureKind::CorruptCheckpointOrManifest {
            generation,
            detail: format!("{denial:?}"),
        },
    }
}

pub(super) fn rebind(reason: RecordServingRebindReason) -> RecoveryFailureKind {
    match reason {
        RecordServingRebindReason::StoreIdentityMismatch
        | RecordServingRebindReason::PhysicalDurabilityStoreMismatch => {
            RecoveryFailureKind::StoreIdentityMismatch
        }
        RecordServingRebindReason::PhysicalDurabilityAdmissionBasisMismatch => {
            RecoveryFailureKind::MediaIoError {
                op: "bind durability policy",
                detail: format!("{reason:?}"),
            }
        }
    }
}

pub(super) fn construction(
    cause: RecordBootstrapFailure,
    report: &RecoveryReportEnvelope,
    wal: &WalReplay,
) -> RecoveryFailureKind {
    match cause {
        RecordBootstrapFailure::PublishedRootReadmission(denial) => {
            bootstrap(denial, report.base_generation)
        }
        RecordBootstrapFailure::PublishedRootRebindRequired(reason) => rebind(reason),
        RecordBootstrapFailure::WorkRuntimeConstruction(
            PhysicalWorkRuntimeConstructionFailure::DurabilityStateReopenRejected(
                PhysicalDurabilityStateReopenFailure::Wal(failure),
            ),
        ) => wal.failure(failure),
        RecordBootstrapFailure::WorkRuntimeConstruction(
            PhysicalWorkRuntimeConstructionFailure::DurabilityStateReopenRejected(failure),
        ) => RecoveryFailureKind::CorruptCheckpointOrManifest {
            generation: report.base_generation,
            detail: format!("{failure:?}"),
        },
        _ => RecoveryFailureKind::MediaIoError {
            op: "construct serving runtime",
            detail: format!("{cause:?}"),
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
