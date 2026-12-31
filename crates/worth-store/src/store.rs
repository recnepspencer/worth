//! The open store: one home's WAL, pages and blobs on one media.

mod admission;
mod cursor;
mod epoch;
mod snapshot;
pub use cursor::{CoveredRange, DurableRange};
pub use snapshot::SnapshotDirectory;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use worth_id::{HomeId, RecoveryEpoch, Stamp};

use crate::manifest::{OpenManifest, MANIFEST_NAME};
use crate::media::FusedMedia;
use crate::recovery::{inspect, Recovered, RecoveredRecord, RecoveryReader};
use crate::wal::{Need, WalLog, WalSettings};
use crate::{
    BlobStore, Commit, DirectoryMode, Durability, DurablyCommitted, Error, FsMedia, Lsn, Media,
    MediaCounterSnapshot, PageRef, PagedNodeStore, PendingCommit, Recovery, StoreConfig, TailFence,
};

/// The target of one open. Keep the path unopened until the caller's
/// program and configuration have been admitted.
pub enum StoreSource {
    Shared(Arc<dyn Media>),
    Directory(PathBuf, DirectoryMode),
}

impl<M: Media + 'static> From<M> for StoreSource {
    fn from(media: M) -> Self {
        Self::Shared(Arc::new(media))
    }
}

/// Borrowed permission to inspect or activate archive enrollment.
pub struct ArchiveControl<'a> {
    pub(crate) store: &'a Store,
}

/// One home's physical storage. Writers hold an exclusive lease.
/// Snapshot inspection refuses mutation at admission and at the media.
/// [`Store::checkpoint`] persists pages and releases the preceding WAL.
pub struct Store {
    snapshot: Option<SnapshotDirectory>,
    pub(crate) replica_config: crate::ReplicaConfig,
    pub(crate) media: Arc<dyn Media>,
    pub(crate) home: HomeId,
    pub(crate) epoch: RecoveryEpoch,
    pub(crate) wal: WalLog,
    pub(crate) pages: PagedNodeStore,
    pub(crate) blobs: BlobStore,
    pub(crate) manifest: Arc<OpenManifest>,
    pub(crate) checkpoints: Mutex<()>,
    /// The admission ceiling of one logical commit.
    pub(crate) max_commit_bytes: u64,
    pub(crate) tail_fence: TailFence,
}

pub(crate) enum OpenEpoch {
    Standalone(u32),
    Voter { term: u32, lease: u32 },
}

pub(crate) type OpenWal = Box<dyn FnOnce(crate::wal::WalTip) -> WalLog + Send + Sync>;
pub(crate) struct Opening<T> {
    pub(crate) media: Arc<FusedMedia>,
    pub(crate) pending: T,
    pub(crate) pages: PagedNodeStore,
    pub(crate) blobs: BlobStore,
    pub(crate) repairs: Vec<crate::blob::recover::BlobRepair>,
    pub(crate) open_wal: OpenWal,
}

impl Store {
    /// An opaque capability for the writer. Snapshots cannot mint.
    pub fn birth_key(&self) -> Result<Option<crate::BirthKey>, Error> {
        if self.is_snapshot() {
            return Ok(None);
        }
        Ok(self.manifest.lock()?.birth_key.clone())
    }

    /// Locks `media`, recovers it and opens the store.
    pub fn open(
        media: impl Media + 'static,
        config: StoreConfig,
    ) -> Result<(Self, Recovery), Error> {
        Self::open_shared(Arc::new(media), config)
    }

    /// [`Store::open`] for media the caller keeps a handle to.
    pub fn open_shared(
        media: Arc<dyn Media>,
        config: StoreConfig,
    ) -> Result<(Self, Recovery), Error> {
        Self::open_from(StoreSource::Shared(media), config)
    }

    /// Opens the requested target under the store's writer lock.
    pub fn open_from(source: StoreSource, config: StoreConfig) -> Result<(Self, Recovery), Error> {
        Self::writer(source, config, None, false, |_, _, _| Ok(()))
            .map(|(store, recovery, ())| (store, recovery))
    }

    /// Rebuild the upper layer once, under the writer lock, before the
    /// first recovery write. A refusal drops the scan and all repair work.
    /// A clean image (nothing to repair beyond a sync) opens without a
    /// write; its first write reserves the epoch instead.
    ///
    /// Scan access grants no independent permission to reserve or repair.
    /// ```compile_fail,E0603
    /// use worth_store::{Media, RecoveryReader};
    /// fn repair(media: &dyn Media, scan: RecoveryReader) {
    ///     worth_store::recovery::reserve(media, scan);
    /// }
    /// ```
    pub fn open_admitted<T, E: From<Error>>(
        source: StoreSource,
        config: StoreConfig,
        admit: impl FnOnce(RecoveryReader, &[PageRef], &[RecoveredRecord]) -> Result<T, E>,
    ) -> Result<(Self, T), E> {
        Self::writer(source, config, None, true, admit).map(|(store, _, value)| (store, value))
    }

    /// Seed empty media strictly above the supplied LSN and epoch.
    /// Existing stores refuse with [`Error::SeedOverHistory`].
    pub fn open_above(
        source: StoreSource,
        config: StoreConfig,
        floor: Stamp,
    ) -> Result<(Self, Recovery), Error> {
        Self::writer(source, config, Some(floor), false, |_, _, _| Ok(()))
            .map(|(store, recovery, ())| (store, recovery))
    }

    /// Fuse and lock exactly once for all roles. The single-use WAL opener
    /// captures this same handle. During base install the tip is not known
    /// until the imported checkpoint and its manifest are durable.
    pub(crate) fn recovered<T>(
        source: StoreSource,
        config: &StoreConfig,
        scan: impl FnOnce(
            &FusedMedia,
            Option<DirectoryMode>,
            crate::StorageBudgetEnvelope,
        ) -> Result<(T, crate::pages::PageTable, OpenEpoch), Error>,
    ) -> Result<Opening<T>, Error> {
        config.validate()?;
        let (media, mode): (Arc<dyn Media>, _) = match source {
            StoreSource::Shared(media) => (media, None),
            StoreSource::Directory(path, mode) => {
                (Arc::new(FsMedia::open_path(&path, Some(mode))?), Some(mode))
            }
        };
        // Don't take the lock between the creator's exclusive file creation
        // and try_lock. Only a read under the lock can admit the manifest.
        if mode == Some(DirectoryMode::ExistingOnly) && media.stat(MANIFEST_NAME)?.is_none() {
            return Err(Error::NotFound {
                name: MANIFEST_NAME.into(),
            });
        }
        let fused = FusedMedia::new(media)?;
        Self::assemble(fused, config, mode, scan)
    }

    fn assemble<T>(
        fused: FusedMedia,
        config: &StoreConfig,
        mode: Option<DirectoryMode>,
        scan: impl FnOnce(
            &FusedMedia,
            Option<DirectoryMode>,
            crate::StorageBudgetEnvelope,
        ) -> Result<(T, crate::pages::PageTable, OpenEpoch), Error>,
    ) -> Result<Opening<T>, Error> {
        let health = fused.health();
        let pool = config.cache_pool();
        let envelope = pool.envelope();
        let (pending, table, epochs) = scan(&fused, mode, envelope)?;
        let (epoch, lease, clustered) = match epochs {
            OpenEpoch::Standalone(epoch) => (epoch, epoch, false),
            OpenEpoch::Voter { term, lease } => (term, lease, true),
        };
        let media = Arc::new(fused);
        let pages = PagedNodeStore::open(media.clone(), config.home, pool, table);
        let (blobs, repairs) =
            BlobStore::scan(media.clone(), lease, config.lease_ttl_epochs, config.blob)?;
        let settings = WalSettings {
            home: config.home,
            epoch,
            clustered,
            policy: config.batching,
            segment_bytes: config.segment_bytes,
            envelope,
        };
        let wal_media = media.clone();
        let open_wal = Box::new(move |tip| WalLog::open(wal_media, health, settings, tip));
        Ok(Opening {
            media,
            pending,
            pages,
            blobs,
            repairs,
            open_wal,
        })
    }

    fn writer<T, E: From<Error>>(
        source: StoreSource,
        config: StoreConfig,
        floor: Option<Stamp>,
        may_defer: bool,
        admit: impl FnOnce(RecoveryReader, &[PageRef], &[RecoveredRecord]) -> Result<T, E>,
    ) -> Result<(Self, Recovery, T), E> {
        let Opening {
            media,
            mut pending,
            pages,
            blobs,
            repairs,
            open_wal,
        } = Self::recovered(source, &config, |fused, mode, envelope| {
            let (pending, table) = inspect(fused, config.home, floor, mode, envelope)?;
            let epoch = pending.epoch.get();
            Ok((pending, table, OpenEpoch::Standalone(epoch)))
        })?;
        let health = media.health();
        pending.install_birth_key(&config)?;
        let reader = pending.reader(&pages, &blobs);
        let (recovered, value) =
            pending.admit(media.as_ref(), reader, (repairs, may_defer), admit)?;
        let Recovered {
            manifest,
            tip,
            recovery,
            deferred,
            tail,
            shared_indexes,
        } = recovered;
        pages.retain(shared_indexes)?;
        let manifest = Arc::new(OpenManifest::new(manifest, health, deferred, tail));
        blobs.gate(manifest.gate());
        let wal = open_wal(tip);
        let store = Self {
            snapshot: None,
            media,
            home: config.home,
            epoch: recovery.report.epoch,
            wal,
            pages,
            blobs,
            manifest,
            checkpoints: Mutex::new(()),
            replica_config: config.replica,
            max_commit_bytes: config.max_commit_bytes,
            tail_fence: config.tail_fence,
        };
        // Replica export scratch never outlives the open that wrote it.
        crate::media::sweep(store.media.as_ref(), crate::media::EXPORT_DIR)?;
        if let Some(enrollment) = store.manifest.lock()?.archive.filter(|a| a.live()) {
            store.wal.resume_hold(enrollment.cap)?;
        }
        Ok((store, recovery, value))
    }

    fn complete<T>(
        &self,
        pending: PendingCommit<T>,
        durability: Durability,
    ) -> Result<Commit<T>, Error> {
        let lsn = pending.lsn().get();
        match durability {
            Durability::StrictFullSync => return self.make_durable(pending).map(Commit::Durable),
            Durability::BarrierSync => self.wal.drive(lsn, Need::Ordered)?,
            Durability::CheckpointSync => self.wal.drive(lsn, Need::Written)?,
            Durability::MemoryOnly => {}
        }
        if self.wal.synced_through() < lsn {
            return Ok(Commit::Pending(pending));
        }
        self.receipt(pending).map(Commit::Durable)
    }

    fn receipt<T>(&self, pending: PendingCommit<T>) -> Result<DurablyCommitted<T>, Error> {
        let pin_tail = self.tail_fence == TailFence::ManifestPinned;
        let coverage = self.sync_through(pending.lsn().get(), pin_tail)?;
        pending.settle(coverage)
    }

    // Enter publication without WAL leadership or the WAL state lock.
    fn sync_through(&self, lsn: u64, pin_tail: bool) -> Result<crate::manifest::Coverage, Error> {
        self.wal.drive(lsn, Need::Durable)?;
        self.manifest
            .cover(self.media.as_ref(), &self.wal, lsn, pin_tail)
    }

    /// Durably advances the on-disk `durable_tail` floor to the current synced
    /// WAL tip, even when opened with [`TailFence::WalDurable`]. Call before
    /// handing a directory to an external read-only snapshot reader if no
    /// checkpoint or close has fenced the tail yet.
    pub fn fence_tail(&self) -> Result<Lsn, Error> {
        let last = self.wal.last_lsn();
        if last == 0 {
            return Ok(Lsn::ZERO);
        }
        self.sync_through(last, true)?;
        Ok(Lsn::new(last))
    }

    /// Waits for a full sync covering `pending` and returns the proof.
    /// Refuses a commit any other open issued, even one of the same home at
    /// the same epoch.
    pub fn make_durable<T>(&self, pending: PendingCommit<T>) -> Result<DurablyCommitted<T>, Error> {
        if !pending.issued_by(self.manifest.issuer()) {
            return Err(Error::ForeignCommit);
        }
        self.receipt(pending)
    }

    /// Writes `pending` to the WAL without fsyncing (`Need::Written`).
    /// Used for evictable, recomputable tier-2 memo saves so they avoid
    /// fsyncs and piggyback durability on the next commit, checkpoint, or close.
    pub fn write_through<T>(&self, pending: PendingCommit<T>) -> Result<(), Error> {
        if !pending.issued_by(self.manifest.issuer()) {
            return Err(Error::ForeignCommit);
        }
        self.complete(pending, Durability::CheckpointSync).map(drop)
    }

    /// Explicit maintenance promotes a shown memory tail without advancing custody.
    pub fn cover_archive_tail(&self, shown: u64) -> Result<(), Error> {
        {
            let manifest = self.manifest.lock()?;
            if shown <= manifest.durable_through || !manifest.archive.is_some_and(|a| a.live()) {
                return Ok(());
            }
        }
        self.sync_through(shown, true).map(drop)
    }

    /// The LSN of the last record committed.
    pub fn last_lsn(&self) -> Lsn {
        Lsn::new(self.wal.last_lsn())
    }

    pub fn home(&self) -> HomeId {
        self.home
    }

    pub fn pages(&self) -> &PagedNodeStore {
        &self.pages
    }

    pub fn blobs(&self) -> &BlobStore {
        &self.blobs
    }

    /// What the media has done so far.
    pub fn media_counters(&self) -> MediaCounterSnapshot {
        self.media.observer().snapshot()
    }
}
