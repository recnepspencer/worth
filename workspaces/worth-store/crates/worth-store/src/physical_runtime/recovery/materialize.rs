use crate::physical_runtime::{
    record_serving::residency::artifact_tree::layout::RecordArtifactDirectories,
    ServingPhysicalRuntime,
};

use super::{
    blob_catalog, blob_retirement, cleanup_orphans, RecoveryCheckpointReason, RecoveryFailureKind,
    RecoveryMediaReason, RecoveryOpen, RecoveryOutcomeKind,
};

pub(super) fn publish(
    runtime: &ServingPhysicalRuntime,
    recovery: &mut RecoveryOpen,
) -> Result<(), RecoveryFailureKind> {
    let RecoveryOpen {
        report,
        wal,
        placement,
        published_generation,
        publication_markers,
        retirement_markers,
        release_checkpoint,
        published_release_roots,
    } = recovery;
    let director = runtime.recovery_publication();
    let media = runtime.recovery_media();
    let (base, free) = director.recovery_base();
    director.restore_selected_release(
        release_checkpoint.as_deref(),
        &wal.published_releases,
        published_release_roots,
    )?;
    let mut orphans = cleanup_orphans::plan(media, &base, &free, &director.recovery_copy_arenas())?;
    let applied = director.stage_recovered_wal(
        runtime,
        *placement,
        std::mem::take(&mut wal.members),
        wal.checkpoint_cutoff,
    )?;
    if director.recovery_base().0.generation() < *published_generation {
        return Err(RecoveryFailureKind::CorruptCheckpointOrManifest {
            generation: *published_generation,
            reason: RecoveryCheckpointReason::MissingPublishedGeneration,
        });
    }
    let catalog = blob_catalog::verify(runtime)?;
    let sync = wal.synchronize(&media.artifact_tree());
    report.reclaimed_wal_segments = wal.removed_segments;
    sync?;
    if !publication_markers.is_empty() {
        media
            .artifact_tree()
            .synchronize_directory(&RecordArtifactDirectories::shared().record_family)
            .map_err(|failure| {
                RecoveryFailureKind::media("synchronize recovered catalog namespace", failure)
            })?;
        orphans.append(publication_markers);
    }
    cleanup_orphans::remove(media, orphans, &mut report.discarded_orphan_files)?;
    let publication_failure = |failure| RecoveryFailureKind::MediaIoError {
        op: "publish recovered root",
        reason: RecoveryMediaReason::Publication(failure),
    };
    director
        .publish_committed_chain()
        .map_err(|failure| publication_failure(failure.into()))?;
    report.replayed_wal_frames = applied.frames;
    report.replayed_wal_bytes = applied.bytes;
    report.recovered_generation = director.recovery_base().0.generation();
    if applied.frames != 0 || wal.truncated || wal.removed_segments != 0 {
        report.outcome = RecoveryOutcomeKind::ReplayedWalTail;
    }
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
    cleanup_orphans::remove(
        media,
        std::mem::take(retirement_markers),
        &mut report.discarded_orphan_files,
    )?;
    report.recovered_generation = director.recovery_base().0.generation();
    report.blob_catalog_verified = true;
    Ok(())
}
