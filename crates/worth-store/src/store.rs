//! The open store: one home's WAL, pages and blobs on one media.

mod cursor;
mod epoch;
pub use cursor::{CoveredRange, DurableRange};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use worth_id::{CommitSeq, HomeId, RecoveryEpoch, Stamp};

use crate::durability::AppendFailure;
use crate::manifest::{OpenManifest, MANIFEST_NAME};
use crate::media::FusedMedia;
use crate::recovery::{inspect, Recovered, RecoveredRecord, RecoveryReader};
use crate::wal::{Need, RecordPayload, WalLog, WalSettings};
use crate::{
    BlobStore, Commit, DirectoryMode, Durability, DurablyCommitted, Error, FsMedia, Lsn, Media,
    MediaCounterSnapshot, PageRef, PagedNodeStore, PendingCommit, Recovery, StoreConfig,
};

/// The target of one open. Keep the path unopened until the caller's
/// program and configuration have been admitted.
pub enum StoreSource {
    Shared(Arc<dyn Media>),
    Directory(PathBuf, DirectoryMode),
}

/// Borrowed permission to inspect or activate archive enrollment.
pub struct ArchiveControl<'a> {
    pub(crate) store: &'a Store,
}

/// One home's physical storage, recovered under an exclusive writer lock.
/// [`Store::checkpoint`] persists pages and releases the preceding WAL.
pub struct Store {
    pub(crate) media: Arc<dyn Media>,
    pub(crate) home: HomeId,
    pub(crate) epoch: RecoveryEpoch,
    pub(crate) wal: WalLog,
    pub(crate) pages: PagedNodeStore,
    pub(crate) blobs: BlobStore,
    pub(crate) manifest: Arc<OpenManifest>,
    pub(crate) checkpoints: Mutex<()>,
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
        let health = fused.health();
        let (pending, table, epochs) = scan(&fused, mode)?;
        let (epoch, lease, clustered) = match epochs {
            OpenEpoch::Standalone(epoch) => (epoch, epoch, false),
            OpenEpoch::Voter { term, lease } => (term, lease, true),
        };
        let media = Arc::new(fused);
        let pages = PagedNodeStore::open(media.clone(), config.home, config.cache_pool(), table);
        let (blobs, repairs) = BlobStore::scan(
            media.clone(),
            health.clone(),
            lease,
            config.lease_ttl_epochs,
            config.blob,
        )?;
        let settings = WalSettings {
            home: config.home,
            epoch,
            clustered,
            policy: config.group_commit,
            segment_bytes: config.segment_bytes,
            envelope: config.envelope,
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
            pending,
            pages,
            blobs,
            repairs,
            open_wal,
        } = Self::recovered(source, &config, |fused, mode| {
            let (pending, table) = inspect(fused, config.home, floor, mode)?;
            let epoch = pending.epoch.get();
            Ok((pending, table, OpenEpoch::Standalone(epoch)))
        })?;
        let health = media.health();
        let reader = pending.reader(&pages, &blobs);
        let (recovered, value) =
            pending.admit(media.as_ref(), reader, (repairs, may_defer), admit)?;
        let Recovered {
            manifest,
            tip,
            recovery,
            deferred,
        } = recovered;
        let manifest = Arc::new(OpenManifest::new(manifest, health, deferred));
        blobs.gate(manifest.gate());
        let wal = open_wal(tip);
        let store = Self {
            media,
            home: config.home,
            epoch: recovery.report.epoch,
            wal,
            pages,
            blobs,
            manifest,
            checkpoints: Mutex::new(()),
        };
        if let Some(enrollment) = store.manifest.lock()?.archive.filter(|a| a.live()) {
            store.wal.resume_hold(enrollment.cap)?;
        }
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
        let pending = self.assign(&[RecordPayload::new(record)?], value, &[], false)?;
        self.complete(pending, durability)
    }

    /// Maximum number of records assigned together under the WAL lock.
    pub const MAX_BATCH_RECORDS: usize = 256;

    /// Limit on the payload grouped ahead of a batch's last record, which
    /// may be one larger action up to the ordinary single-frame limit.
    pub const MAX_BATCH_BYTES: usize = 256 << 10;

    /// Check single-frame admission without assigning a WAL position.
    pub fn validate_record(record: &[u8]) -> Result<(), Error> {
        RecordPayload::new(record).map(drop)
    }

    /// Assign contiguous LSNs in input order. The receipt for the final
    /// LSN covers the entire prefix, including every record in this batch.
    /// Validate every length before reserving anything. Each record remains
    /// an independent crash-recovery unit. A failed flush is indeterminate.
    pub fn commit_batch(
        &self,
        records: &[&[u8]],
        durability: Durability,
    ) -> Result<Commit<()>, Error> {
        let pending = self.assign_with_blobs(records, &[], false)?;
        self.complete(pending, durability)
    }

    /// Reserve a batch. A spill can fail after its positions are taken.
    pub fn assign_with_blobs(
        &self,
        records: &[&[u8]],
        blobs: &[crate::BlobCharges],
        maintenance: bool,
    ) -> Result<PendingCommit<()>, AppendFailure> {
        use AppendFailure::Rejected;
        if !blobs.is_empty() && records.len() != blobs.len() {
            return Err(Rejected(Error::InvalidConfig {
                reason: "blob charges must match the WAL batch",
            }));
        }
        if !(1..=Self::MAX_BATCH_RECORDS).contains(&records.len()) {
            return Err(Rejected(Error::InvalidConfig {
                reason: "a WAL batch needs 1 to 256 records",
            }));
        }
        if let [one] = records {
            let payload = RecordPayload::new(one).map_err(Rejected)?;
            return self.assign(&[payload], (), blobs, maintenance);
        }
        let payloads = records
            .iter()
            .map(|bytes| RecordPayload::new(bytes))
            .collect::<Result<Vec<_>, _>>()
            .map_err(Rejected)?;
        let ahead = records.split_last().map_or(&[][..], |(_, ahead)| ahead);
        let bytes = worth_id::usize_to_u64(ahead.iter().map(|r| r.len()).sum());
        if bytes > worth_id::usize_to_u64(Self::MAX_BATCH_BYTES) {
            return Err(Rejected(Error::TooLarge {
                bytes,
                limit: worth_id::usize_to_u64(Self::MAX_BATCH_BYTES),
            }));
        }
        self.assign(&payloads, (), blobs, maintenance)
    }

    fn assign<T>(
        &self,
        records: &[RecordPayload<'_>],
        value: T,
        blobs: &[crate::BlobCharges],
        maintenance: bool,
    ) -> Result<PendingCommit<T>, AppendFailure> {
        self.reserve_epoch().map_err(AppendFailure::Rejected)?;
        let pins = blobs
            .iter()
            .map(|row| self.blobs.pin_charges(row))
            .collect::<Result<_, _>>()
            .map_err(AppendFailure::Rejected)?;
        let (lsn, spill) = self
            .wal
            .reserve(records, pins, maintenance)
            .map_err(AppendFailure::Rejected)?;
        if spill {
            self.wal
                .drive(lsn, Need::Written)
                .map_err(AppendFailure::Uncertain)?;
        }
        let lsn = Lsn::new(lsn);
        let stamp = Stamp::new(self.epoch, CommitSeq::new(lsn.get()));
        let issuer = self.manifest.issuer();
        Ok(PendingCommit::new(value, lsn, stamp, issuer))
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
        let coverage = self.sync_through(pending.lsn().get())?;
        pending.settle(coverage)
    }

    // Enter publication without WAL leadership or the WAL state lock.
    fn sync_through(&self, lsn: u64) -> Result<crate::manifest::Coverage, Error> {
        self.wal.drive(lsn, Need::Durable)?;
        self.manifest.cover(self.media.as_ref(), &self.wal, lsn)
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

    /// Explicit maintenance promotes a shown memory tail without advancing custody.
    pub fn cover_archive_tail(&self, shown: u64) -> Result<(), Error> {
        {
            let manifest = self.manifest.lock()?;
            if shown <= manifest.durable_through || !manifest.archive.is_some_and(|a| a.live()) {
                return Ok(());
            }
        }
        self.sync_through(shown).map(drop)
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
