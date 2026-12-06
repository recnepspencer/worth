#[cfg(test)]
mod checkpoint_backup_tests;
mod checkpoint_backup_verification;

pub use checkpoint_backup_verification::{
    checkpoint_backup_frontier_digest, verify_bounded_checkpoint_backup_artifact_from_reader,
    BoundedCheckpointBackupDenial, BoundedCheckpointBackupObservation,
    BoundedCheckpointBackupVerificationRequest,
};
mod bounded_physical_artifact;
pub use bounded_physical_artifact::{
    verify_bounded_extent_artifact_from_reader, verify_bounded_page_artifact_from_reader,
    verify_bounded_root_manifest_artifact_from_reader, BoundedPhysicalArtifactDenial,
    BoundedPhysicalArtifactObservation, VerifiedRootManifestArtifact,
};
