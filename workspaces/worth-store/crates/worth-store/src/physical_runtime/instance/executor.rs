use worth_store_physical_backend::QualifiedFilesystemMedia;

use crate::physical_runtime::{PhysicalExecutorCommand, PhysicalExecutorDispatch};

mod arena_presence;
mod checkpoint;
mod effect_door;
mod inspection_read;
mod metadata_read;
mod publication;
mod range_read;
mod range_write;
mod recovery_obligation;
mod residency_writeback;
mod wal_append;
mod wal_barrier;
mod wal_reclamation;
mod wal_segment_create;
#[cfg(feature = "certification-test-authority")]
mod yieldpoint;

#[cfg(feature = "certification-test-authority")]
pub use yieldpoint::{
    CertificationPhysicalExecutionCheckpoint, CertificationPhysicalExecutionPauseGate,
};

/// Sole owner of the qualified media route used by physical work. Every
/// effect it dispatches passes the instance executor `io` first.
pub(in crate::physical_runtime) struct PhysicalWorkExecutor {
    media: worth_store_physical_backend::ServingFilesystemMedia,
    io: std::sync::Arc<crate::physical_runtime::executor::PhysicalExecutor>,
    recovery: crate::physical_runtime::work::PhysicalEffectJournal,
    arenas: arena_presence::ExtentArenaPresence,
    #[cfg(feature = "certification-test-authority")]
    frame_cache:
        std::sync::OnceLock<std::sync::Weak<crate::physical_runtime::cache::PhysicalFrameCache>>,
    #[cfg(feature = "certification-test-authority")]
    certification_yieldpoints: yieldpoint::PhysicalExecutorYieldpointOwner,
}

impl PhysicalWorkExecutor {
    pub(super) fn new(
        media: QualifiedFilesystemMedia,
        io: std::sync::Arc<crate::physical_runtime::executor::PhysicalExecutor>,
    ) -> Self {
        let recovery = crate::physical_runtime::work::PhysicalEffectJournal::new(&media);
        Self {
            media: media.into_serving(),
            io,
            recovery,
            arenas: arena_presence::ExtentArenaPresence::new(),
            #[cfg(feature = "certification-test-authority")]
            frame_cache: std::sync::OnceLock::new(),
            #[cfg(feature = "certification-test-authority")]
            certification_yieldpoints: yieldpoint::PhysicalExecutorYieldpointOwner::new(),
        }
    }

    #[cfg(feature = "certification-test-authority")]
    pub(super) fn bind_frame_cache(
        &self,
        cache: &std::sync::Arc<crate::physical_runtime::cache::PhysicalFrameCache>,
    ) {
        self.frame_cache
            .set(std::sync::Arc::downgrade(cache))
            .expect("executor binds the serving frame cache once");
    }

    #[cfg(feature = "certification-test-authority")]
    fn frame_cache(
        &self,
    ) -> Option<std::sync::Arc<crate::physical_runtime::cache::PhysicalFrameCache>> {
        self.frame_cache.get().and_then(std::sync::Weak::upgrade)
    }

    pub(super) fn inspect_recovery(
        media: &QualifiedFilesystemMedia,
        limit: usize,
    ) -> crate::physical_runtime::work::PhysicalEffectRecoveryInventory {
        crate::physical_runtime::work::PhysicalEffectRecoveryInventory::inspect(media, limit)
    }

    pub(in crate::physical_runtime) fn record_serving_media(&self) -> &QualifiedFilesystemMedia {
        &self.media
    }

    pub(in crate::physical_runtime) fn recovery_journal_counters(
        &self,
    ) -> crate::physical_runtime::PhysicalRecoveryJournalCounters {
        self.recovery.counters()
    }

    pub(in crate::physical_runtime) fn shared_media(
        &self,
    ) -> std::sync::Arc<QualifiedFilesystemMedia> {
        self.media.shared_view()
    }

    pub(in crate::physical_runtime) fn into_media(
        self,
    ) -> worth_store_physical_backend::ServingFilesystemMedia {
        self.media
    }

    pub(in crate::physical_runtime) fn dispatch(
        &self,
        command: PhysicalExecutorCommand,
    ) -> Result<PhysicalExecutorDispatch, crate::physical_runtime::PhysicalWorkPreEffectDenial>
    {
        #[cfg(feature = "certification-test-authority")]
        self.certification_yieldpoints
            .pause(CertificationPhysicalExecutionCheckpoint::BeforeBackendDispatch);
        match command {
            PhysicalExecutorCommand::Inspection(command) => self.dispatch_inspection(command),
            PhysicalExecutorCommand::Metadata(command) => self.dispatch_metadata(command),
            PhysicalExecutorCommand::Read(command) => self.dispatch_read(command),
            PhysicalExecutorCommand::ExactWrite(command) => self.dispatch_exact_write(command),
            PhysicalExecutorCommand::Publication(command) => {
                self.dispatch_publication_write(command)
            }
            PhysicalExecutorCommand::NewArtifact(command) => self.dispatch_new_artifact(command),
            PhysicalExecutorCommand::PublicationEffect(command)
            | PhysicalExecutorCommand::RootPublicationEffect(command) => {
                self.dispatch_publication_effect(command)
            }
            PhysicalExecutorCommand::ResidencyWriteback(command) => {
                self.dispatch_residency_writeback(command)
            }
            PhysicalExecutorCommand::WalAppend(command) => self.dispatch_wal_append(command),
            PhysicalExecutorCommand::WalSegmentCreate(command) => {
                self.dispatch_wal_segment_create(command)
            }
            PhysicalExecutorCommand::WalBarrier(command) => self.dispatch_wal_barrier(command),
            PhysicalExecutorCommand::Checkpoint(command) => self.dispatch_checkpoint(command),
            PhysicalExecutorCommand::WalReclamation(command) => {
                self.dispatch_wal_reclamation(command)
            }
        }
    }

    #[cfg(feature = "certification-test-authority")]
    pub(in crate::physical_runtime) fn pause_at_for_certification(
        &self,
        checkpoint: CertificationPhysicalExecutionCheckpoint,
    ) -> CertificationPhysicalExecutionPauseGate {
        self.certification_yieldpoints.install(checkpoint)
    }
}
