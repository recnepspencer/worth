//! Retain the Store's typed refusal and project the existing Home refusal kind.
use super::{ApplicationHomePhysicalRefusalKind as Kind, Refusal, Stage};
use worth_store::physical_runtime::{RecoveryFailureKind, RecoveryFailureReport};

pub(super) fn classify(failure: RecoveryFailureReport) -> Refusal {
    let mut refusal = Refusal::new(Stage::Recovery, "Physical Store recovery refused");
    if let RecoveryFailureKind::UnsupportedFormatVersion { found, .. } = failure.kind {
        refusal.kind = Kind::UnsupportedRootSchema { observed: found };
    }
    let progress = &failure.partial_report;
    refusal.recovery_effects = Some(
        progress
            .discarded_orphan_files
            .saturating_add(progress.reclaimed_wal_segments)
            .saturating_add(progress.replayed_wal_frames),
    );
    refusal.recovery_failure = Some(Box::new(failure));
    refusal
}
