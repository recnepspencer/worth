use crate::physical_runtime::{
    record_serving::residency::artifact_tree::layout::RecordArtifactDirectories,
    ServingPhysicalRuntime,
};

use super::{
    blob_catalog, cleanup_orphans, RecoveryFailureKind, RecoveryOpen, RecoveryOutcomeKind,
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
    } = recovery;
    let director = runtime.recovery_publication();
    let media = runtime.recovery_media();
    let (base, free) = director.recovery_base();
    let mut orphans = cleanup_orphans::plan(media, &base, &free, &director.recovery_copy_arenas())?;
    let applied = director.stage_recovered_wal(*placement, std::mem::take(&mut wal.members))?;
    if director.recovery_base().0.generation() < *published_generation {
        return Err(RecoveryFailureKind::CorruptCheckpointOrManifest {
            generation: *published_generation,
            detail: "retained WAL cannot reconstruct the catalog's published generation".into(),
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
            .map_err(|failure| RecoveryFailureKind::MediaIoError {
                op: "synchronize recovered catalog namespace",
                detail: format!("{failure:?}"),
            })?;
        orphans.append(publication_markers);
    }
    cleanup_orphans::remove(media, orphans, &mut report.discarded_orphan_files)?;
    director
        .publish_committed_chain()
        .map_err(|failure| RecoveryFailureKind::MediaIoError {
            op: "publish recovered root",
            detail: format!("{failure:?}"),
        })?;
    report.replayed_wal_frames = applied.frames;
    report.replayed_wal_bytes = applied.bytes;
    report.recovered_generation = director.recovery_base().0.generation();
    if applied.frames != 0 || wal.truncated || wal.removed_segments != 0 {
        report.outcome = RecoveryOutcomeKind::ReplayedWalTail;
    }
    director.settle_recovered_wal(&applied)?;
    if matches!(catalog, blob_catalog::CatalogState::NeedsRebuild) {
        let rebuilt = blob_catalog::rebuild(runtime, *placement);
        report.recovered_generation = director.recovery_base().0.generation();
        rebuilt?;
    }
    report.blob_catalog_verified = true;
    Ok(())
}
