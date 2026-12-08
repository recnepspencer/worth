use crate::physical_runtime::{
    record_serving::residency::artifact_tree::layout::RecordArtifactDirectories,
    ServingPhysicalRuntime,
};

use super::{
    blob_catalog, blob_retirement, cleanup_orphans, RecoveryCheckpointReason, RecoveryFailureKind,
    RecoveryMediaReason, RecoveryOpen, RecoveryOutcomeKind,
};
#[cfg(feature = "certification-test-authority")]
use super::{pause, PhysicalRecoveryYieldpointStage as Stage};

pub(super) fn publish(
    runtime: &ServingPhysicalRuntime,
    recovery: &mut RecoveryOpen,
) -> Result<(), RecoveryFailureKind> {
    let RecoveryOpen {
        report,
        wal,
        placement,
        published_generation,
        obligations,
        release_checkpoint,
        published_release_roots,
        #[cfg(feature = "certification-test-authority")]
        yieldpoint,
    } = recovery;
    let director = runtime.recovery_publication();
    let media = runtime.recovery_media();
    let (base, free) = director.recovery_base();
    director.restore_selected_release(
        release_checkpoint.as_deref(),
        &wal.published_releases,
        published_release_roots,
    )?;
    let copy_arenas = director.recovery_copy_arenas();
    let orphans = cleanup_orphans::plan(media, &base, &free, &copy_arenas)?;
    let applied = director.stage_recovered_wal(
        runtime,
        *placement,
        std::mem::take(&mut wal.members),
        wal.checkpoint_cutoff,
        obligations.observes_replayed_arenas(),
    )?;
    if director.recovery_base().0.generation() < *published_generation {
        return Err(RecoveryFailureKind::CorruptCheckpointOrManifest {
            generation: *published_generation,
            reason: RecoveryCheckpointReason::MissingPublishedGeneration,
        });
    }
    let catalog = blob_catalog::verify(runtime)?;
    #[cfg(feature = "certification-test-authority")]
    pause(yieldpoint.as_ref(), Stage::WalStaged)?;
    let sync = wal.synchronize(&media.artifact_tree());
    report.reclaimed_wal_segments = wal.removed_segments;
    sync?;
    cleanup_orphans::remove(media, orphans, &mut report.discarded_orphan_files)?;
    #[cfg(feature = "certification-test-authority")]
    if report.discarded_orphan_files > 0 {
        pause(yieldpoint.as_ref(), Stage::OrphansRemoved)?;
    }
    let publication_failure = |failure| RecoveryFailureKind::MediaIoError {
        op: "publish recovered root",
        reason: RecoveryMediaReason::Publication(failure),
    };
    let published = director
        .publish_committed_chain()
        .map_err(|failure| publication_failure(failure.into()))?;
    report.replayed_wal_frames = applied.frames;
    report.replayed_wal_bytes = applied.bytes;
    report.recovered_generation = director.recovery_base().0.generation();
    if applied.frames != 0 || wal.truncated || wal.removed_segments != 0 {
        report.outcome = RecoveryOutcomeKind::ReplayedWalTail;
    }
    #[cfg(feature = "certification-test-authority")]
    pause(yieldpoint.as_ref(), Stage::RootPublicationComplete)?;
    // Settle the native intent before a rebuild acquires publication authority.
    if blob_retirement::settle(runtime, applied.blob_drops, report)? {
        report.outcome = RecoveryOutcomeKind::ReplayedWalTail;
    }
    if matches!(catalog, blob_catalog::CatalogState::NeedsRebuild) {
        blob_catalog::rebuild(runtime, *placement)?;
        director
            .publish_committed_chain()
            .map_err(|failure| publication_failure(failure.into()))?;
        report.recovered_generation = director.recovery_base().0.generation();
    }
    report.recovered_generation = director.recovery_base().0.generation();
    let artifacts = RecordArtifactDirectories::shared();
    let markers = std::mem::take(obligations).settle(
        media,
        report,
        published,
        &applied.arena_writes,
        |artifact| {
            cleanup_orphans::is_orphan(
                artifacts.artifact_directory(artifact),
                &artifact.file_name(),
                &base,
                &free,
                &copy_arenas,
            )
        },
    )?;
    #[cfg(feature = "certification-test-authority")]
    if !markers.is_empty() {
        pause(yieldpoint.as_ref(), Stage::ObligationDischarge)?;
    }
    cleanup_orphans::remove(media, markers, &mut report.discarded_orphan_files)?;
    report.blob_catalog_verified = true;
    #[cfg(feature = "certification-test-authority")]
    pause(yieldpoint.as_ref(), Stage::ServingHandoff)?;
    Ok(())
}
