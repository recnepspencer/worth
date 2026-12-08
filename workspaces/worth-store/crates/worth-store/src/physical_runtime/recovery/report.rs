use std::{fmt, time::Duration};

use super::reasons::*;

use worth_store_physical_format::store_namespace::StableStoreIdentity;

use crate::physical_runtime::{executor::RefusalDisposition, ServingPhysicalRuntime};

/// Selects whether opening a physical Store may initialize its record family.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalOpenMode {
    CreateIfMissing,
    OpenExisting,
    CreateNew,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryOutcomeKind {
    CleanOpen,
    ReplayedWalTail,
    CreatedFresh,
}

/// Versioned diagnostic snapshot for one physical Store open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryReportEnvelope {
    pub report_version: u16,
    pub store_identity: StableStoreIdentity,
    pub outcome: RecoveryOutcomeKind,
    pub base_generation: u64,
    pub recovered_generation: u64,
    pub replayed_wal_frames: u64,
    pub replayed_wal_bytes: u64,
    pub discarded_orphan_files: u64,
    pub reclaimed_wal_segments: u64,
    pub blob_catalog_verified: bool,
    pub elapsed_micros: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecoveryFailureKind {
    UnsupportedFormatVersion {
        found: u32,
        supported: u16,
    },
    StoreIdentityMismatch,
    StoreMissing,
    StoreAlreadyExists,
    PolicyDenied(RecoveryPolicyDenial),
    CorruptRootSelector {
        reason: RecoverySelectorReason,
    },
    CorruptCheckpointOrManifest {
        generation: u64,
        reason: RecoveryCheckpointReason,
    },
    CorruptWalTail {
        segment_id: u64,
        offset: u64,
        reason: RecoveryWalReason,
    },
    ResourceLimitExceeded {
        limit: &'static str,
        observed: u64,
        cap: u64,
    },
    MediaIoError {
        op: &'static str,
        reason: RecoveryMediaReason,
    },
    #[cfg(feature = "certification-test-authority")]
    Interrupted {
        stage: crate::physical_runtime::PhysicalRecoveryYieldpointStage,
        wait: crate::physical_runtime::PhysicalRecoveryYieldpointWaitResult,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryFailureReport {
    pub kind: RecoveryFailureKind,
    pub disposition: RefusalDisposition,
    pub partial_report: RecoveryReportEnvelope,
}

impl fmt::Display for RecoveryFailureReport {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "physical Store open refused ({:?}): {:?}",
            self.disposition, self.kind
        )
    }
}

impl std::error::Error for RecoveryFailureReport {}

pub struct PhysicalOpenOutcome {
    pub runtime: ServingPhysicalRuntime,
    pub report: RecoveryReportEnvelope,
}

impl fmt::Debug for PhysicalOpenOutcome {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PhysicalOpenOutcome")
            .field("report", &self.report)
            .finish_non_exhaustive()
    }
}

impl RecoveryReportEnvelope {
    pub(super) fn new(store_identity: StableStoreIdentity) -> Self {
        Self {
            report_version: 1,
            store_identity,
            outcome: RecoveryOutcomeKind::CleanOpen,
            base_generation: 0,
            recovered_generation: 0,
            replayed_wal_frames: 0,
            replayed_wal_bytes: 0,
            discarded_orphan_files: 0,
            reclaimed_wal_segments: 0,
            blob_catalog_verified: false,
            elapsed_micros: 0,
        }
    }

    pub(super) fn finish(&mut self, elapsed: Duration) {
        self.elapsed_micros = elapsed.as_micros().try_into().unwrap_or(u64::MAX);
    }
}

impl RecoveryFailureKind {
    pub(super) const fn disposition(&self) -> RefusalDisposition {
        match self {
            Self::UnsupportedFormatVersion { .. }
            | Self::StoreMissing
            | Self::StoreAlreadyExists
            | Self::PolicyDenied(_)
            | Self::ResourceLimitExceeded { .. } => RefusalDisposition::PolicyOrBudgetDenied,
            Self::StoreIdentityMismatch
            | Self::CorruptRootSelector { .. }
            | Self::CorruptCheckpointOrManifest { .. }
            | Self::CorruptWalTail { .. }
            | Self::MediaIoError { .. } => RefusalDisposition::MediaOrIntegrityFault,
            #[cfg(feature = "certification-test-authority")]
            Self::Interrupted { .. } => RefusalDisposition::MediaOrIntegrityFault,
        }
    }
}

impl RecoveryFailureKind {
    pub(in crate::physical_runtime) const fn media(
        op: &'static str,
        failure: worth_store_physical_backend::ArtifactTreeFailure,
    ) -> Self {
        Self::MediaIoError {
            op,
            reason: RecoveryMediaReason::Artifact(failure),
        }
    }
}
