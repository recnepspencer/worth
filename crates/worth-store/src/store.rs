//! The open store: one home's WAL, pages and blobs on one media.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use worth_id::{CommitSeq, HomeId, RecoveryEpoch, Stamp};

use crate::durability::mint;
use crate::manifest::Manifest;
use crate::media::FusedMedia;
use crate::recovery::{inspect, reserve, Recovered, RecoveredRecord, RecoveryReader};
use crate::wal::{Need, RecordPayload, WalLog, WalSettings};
use crate::{
    BlobStore, Commit, DirectoryMode, Durability, DurablyCommitted, Error, FsMedia, Lsn, Media,
    MediaCounterSnapshot, PageRef, PagedNodeStore, PendingCommit, Recovery, StoreConfig,
};

/// Numbers every open in this process, so a [`PendingCommit`] names the one
/// open that issued it: two stores may share a home and an epoch (two copies
/// of one home on different media), but never an open.
static NEXT_OPEN: AtomicU64 = AtomicU64::new(1);

/// The target of one open. Keep the path unopened until the caller's
/// program and configuration have been admitted.
pub enum StoreSource {
    Shared(Arc<dyn Media>),
    Directory(PathBuf, DirectoryMode),
}

/// One home's physical storage.
///
/// Opening a store recovers it (see [`Recovery`]); while it is open it holds
/// the media's exclusive writer lock. Records are committed to the WAL at a
/// chosen [`Durability`], tree pages live in the [`PagedNodeStore`] and
/// large values in the [`BlobStore`]; [`Store::checkpoint`] persists the
/// pages and lets the WAL before a cutoff go.
pub struct Store {
    pub(crate) media: Arc<dyn Media>,
    pub(crate) home: HomeId,
    pub(crate) epoch: RecoveryEpoch,
    /// This open's number from `NEXT_OPEN`.
    open: u64,
    pub(crate) wal: WalLog,
    pub(crate) pages: PagedNodeStore,
    pub(crate) blobs: BlobStore,
    pub(crate) manifest: Mutex<Manifest>,
}

impl Store {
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
        Self::recovered(source, config, None, |_, _, _| Ok(()))
            .map(|(store, recovery, ())| (store, recovery))
    }

    /// Rebuild the upper layer once, under the writer lock, before the
    /// first recovery write. A refusal drops the scan and all repair work.
    pub fn open_admitted<T, E: From<Error>>(
        source: StoreSource,
        config: StoreConfig,
        admit: impl FnOnce(RecoveryReader, &[PageRef], &[RecoveredRecord]) -> Result<T, E>,
    ) -> Result<(Self, T), E> {
        Self::recovered(source, config, None, admit).map(|(store, _, value)| (store, value))
    }

    /// Starts a store on empty `media` whose log resumes strictly above
    /// `floor`: every LSN it issues exceeds the floor's, and every stamp
    /// carries a later epoch, so a store seeded with another store's state
    /// as of `floor` never reissues a stamp, or an id derived from an LSN,
    /// that the state already holds. Media that already hold a store refuse
    /// with [`Error::SeedOverHistory`].
    pub fn open_above(
        media: Arc<dyn Media>,
        config: StoreConfig,
        floor: Stamp,
    ) -> Result<(Self, Recovery), Error> {
        Self::recovered(
            StoreSource::Shared(media),
            config,
            Some(floor),
            |_, _, _| Ok(()),
        )
        .map(|(store, recovery, ())| (store, recovery))
    }

    fn recovered<T, E: From<Error>>(
        source: StoreSource,
        config: StoreConfig,
        floor: Option<Stamp>,
        admit: impl FnOnce(RecoveryReader, &[PageRef], &[RecoveredRecord]) -> Result<T, E>,
    ) -> Result<(Self, Recovery, T), E> {
        config.validate()?;
        let (media, mode): (Arc<dyn Media>, _) = match source {
            StoreSource::Shared(media) => (media, None),
            StoreSource::Directory(path, mode) => {
                (Arc::new(FsMedia::open_path(&path, Some(mode))?), Some(mode))
            }
        };
        let fused = FusedMedia::new(media);
        let health = fused.health();
        let media: Arc<dyn Media> = Arc::new(fused);
        let (pending, table) = inspect(media.as_ref(), config.home, floor, mode)?;
        let pages = PagedNodeStore::open(media.clone(), config.home, config.cache_pool(), table);
        let (blobs, repairs) = BlobStore::scan(
            media.clone(),
            health.clone(),
            pending.epoch.get(),
            config.lease_ttl_epochs,
            config.blob,
        )?;
        let reader = RecoveryReader {
            pages: pages.clone(),
            blobs: blobs.clone(),
        };
        let value = admit(reader, pending.roots(), pending.records())?;
        let Recovered {
            manifest,
            tip,
            recovery,
        } = reserve(media.as_ref(), pending)?;
        for repair in repairs {
            repair.apply(media.as_ref())?;
        }
        let settings = WalSettings {
            home: config.home,
            epoch: manifest.epoch,
            policy: config.group_commit,
            segment_bytes: config.segment_bytes,
            envelope: config.envelope,
        };
        let wal = WalLog::open(media.clone(), health, settings, tip);
        let store = Self {
            media,
            home: config.home,
            epoch: RecoveryEpoch::new(manifest.epoch),
            open: NEXT_OPEN.fetch_add(1, Ordering::Relaxed),
            wal,
            pages,
            blobs,
            manifest: Mutex::new(manifest),
        };
        Ok((store, recovery, value))
    }

    /// Appends `record` to the WAL and returns once it is as durable as
    /// `durability` promises: a [`DurablyCommitted`] proof when it already
    /// survives power loss, otherwise a [`PendingCommit`].
    pub fn commit<T>(
        &self,
        record: &[u8],
        durability: Durability,
        value: T,
    ) -> Result<Commit<T>, Error> {
        let (lsn, durable) = self.append(record, durability)?;
        let stamp = Stamp::new(self.epoch, CommitSeq::new(lsn.get()));
        Ok(if durable {
            Commit::Durable(mint(value, lsn, stamp))
        } else {
            Commit::Pending(PendingCommit::new(value, lsn, stamp, self.open))
        })
    }

    fn append(&self, record: &[u8], durability: Durability) -> Result<(Lsn, bool), Error> {
        let record = RecordPayload::new(record)?;
        let need = match durability {
            Durability::StrictFullSync => Some(Need::Durable),
            Durability::BarrierSync => Some(Need::Ordered),
            Durability::CheckpointSync => Some(Need::Written),
            Durability::MemoryOnly => None,
        };
        let lsn = self.wal.append(record, need)?;
        Ok((Lsn::new(lsn), self.wal.reached(lsn, Need::Durable)))
    }

    /// Waits for a full sync covering `pending` and returns the proof.
    /// Refuses a commit any other open issued, even one of the same home at
    /// the same epoch.
    pub fn make_durable<T>(&self, pending: PendingCommit<T>) -> Result<DurablyCommitted<T>, Error> {
        if !pending.issued_by(self.open) {
            return Err(Error::ForeignCommit);
        }
        self.wal.drive(pending.lsn().get(), Need::Durable)?;
        Ok(pending.settle())
    }

    /// The LSN of the last record committed.
    pub fn last_lsn(&self) -> Lsn {
        Lsn::new(self.wal.last_lsn())
    }

    pub fn home(&self) -> HomeId {
        self.home
    }

    /// The recovery epoch this open reserved.
    pub fn epoch(&self) -> RecoveryEpoch {
        self.epoch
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

    pub(crate) fn manifest(&self) -> MutexGuard<'_, Manifest> {
        self.manifest
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}
