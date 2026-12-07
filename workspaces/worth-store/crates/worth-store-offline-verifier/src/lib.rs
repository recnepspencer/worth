#![forbid(unsafe_code)]
//!
//! Raw callers cannot promote declarations into confirmed offline truth:
//!
//! ```compile_fail
//! use worth_store_offline_verifier::{
//!     OfflineFileTruthEvidence, OfflineSecurityEvidencePosture,
//! };
//!
//! let _forged = OfflineFileTruthEvidence::new("authority.manifest")
//!     .with_authenticity(OfflineSecurityEvidencePosture::Confirmed);
//! ```

mod backup_verification;
mod boundary;
mod c8_recovery_observation;
mod durable_record_manifest;
mod export_bundle_observation;
mod forensic_acquisition;
mod hostile_physical_truth;
mod inspection;
mod media_acquisition;
mod record_topology_canonical_basis;
mod scan;
mod truth_composition;

pub use backup_verification::{
    checkpoint_backup_frontier_digest, verify_bounded_checkpoint_backup_artifact_from_reader,
    BoundedCheckpointBackupDenial, BoundedCheckpointBackupObservation,
    BoundedCheckpointBackupVerificationRequest,
};
pub use backup_verification::{
    verify_bounded_extent_artifact_from_reader, verify_bounded_page_artifact_from_reader,
    verify_bounded_root_manifest_artifact_from_reader, BoundedPhysicalArtifactDenial,
    BoundedPhysicalArtifactObservation, VerifiedRootManifestArtifact,
};
pub use boundary::OfflineVerifierBoundarySeam;
pub use c8_recovery_observation::{
    observe_recovery_artifacts, RecoveryObserverCounters, RecoveryObserverDecodeDenial,
    RecoveryObserverLimits, RecoveryObserverLimitsDenial, RecoveryObserverObservationDenial,
    RecoveryObserverObservationFailure, RecoveryObserverReport,
    RECOVERY_OBSERVER_REPORT_COMPATIBILITY_WINDOW, RECOVERY_OBSERVER_REPORT_PROTOCOL,
    RECOVERY_OBSERVER_REPORT_VERSION,
};
pub use durable_record_manifest::{
    walk_current_durable_record_manifest, walk_non_current_durable_record_manifest,
    OfflineAllocationClass, OfflineDurableManifestDenial, OfflineDurableManifestWalk,
    OfflineFreeSpaceMembership, OfflineRecordIdentity, OfflineRecordPayloadObservation,
    OfflineRecordPlacement, OfflineSegmentPageMembership,
};
pub use export_bundle_observation::{
    inspect_offline_export_bundle, OfflineExportBundleObservation,
    OfflineExportBundleObservationDenial, OfflineExportChunkDeclaration,
    OfflineExportDigestEvidence,
};
pub use forensic_acquisition::{
    ForensicAcquisitionCounters, ForensicAcquisitionDenial, ForensicAcquisitionIntent,
    ForensicAcquisitionPlan, ForensicAcquisitionProgress, ForensicAcquisitionSession,
    ForensicBundle, ForensicBundleRange, ForensicCustodyRecord, ForensicEvidencePosture,
    ForensicRangePosture,
};
pub use hostile_physical_truth::{
    observe_hostile_physical_truth, OfflineHostileArtifactObservation,
    OfflineHostileCurrentRecordTruth, OfflineHostilePhysicalTruthBudget,
    OfflineHostilePhysicalTruthBudgetDenial, OfflineHostilePhysicalTruthDenial,
    OfflineHostilePhysicalTruthObservation,
};
pub use inspection::{
    classify_offline_artifact_family, observe_bounded_physical_bytes,
    OfflinePhysicalArtifactFamily, OfflineStructuralObservation,
};
pub use inspection::{
    OfflineInspectionBudget, OfflineInspectionCancellation, OfflineInspectionCheckpoint,
    OfflineInspectionCheckpointCodecDenial, OfflineInspectionClock, OfflineInspectionCounters,
    OfflineInspectionDenial, OfflineInspectionProgress, OfflineInspectionScope,
    OfflineInspectionSession, OfflineMediaAcquisitionBudget, OfflineStoreInspection,
    OfflineStructuralIdentification, OfflineWalkedFile, RestartingOfflineScanDenial,
    RestartingOfflineScanReceipt, StructurallyWalkedMedia,
};
pub use media_acquisition::{
    OfflineMediaAcquisitionDenial, OfflineMediaAcquisitionDimension, UntrustedOfflineMediaSet,
};
pub use record_topology_canonical_basis::{
    lower_offline_record_publication_canonical_basis, OfflineRecordTopologyCanonicalBasisOutcome,
};
pub use scan::{
    offline_repair_scan_background_pressure_shape,
    offline_verification_pressure_background_pressure_shape,
};
pub use truth_composition::{
    compose_operational_truth, CanonicalPhysicalCoverageProof, EvidenceBoundTruthRegion,
    OfflineAuthorityClass, OfflineFileTruthEvidence, OfflineIntegrityObservation,
    OfflineIntegrityPosture, OfflineRecoveryAvailability, OfflineSecurityEvidencePosture,
    OfflineTruthEvidenceAdmissionDenial, OfflineTruthEvidenceReferences, OfflineTruthEvidenceSet,
    OperationalTruthCompositionBudget, OperationalTruthCompositionDenial, OperationalTruthRegion,
    OperationalTruthReport,
};
pub use truth_composition::{
    discover_recovery_candidates, ObservedRecoveryFrontier, RecoveryCandidate,
    RecoveryCandidateConfidence, RecoveryCandidateDiscoveryDenial, RecoveryCandidateObservation,
    RecoveryCandidateSet,
};
