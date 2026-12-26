//! Import-only ownership. Never return Store, writable pages or a blob
//! writer from this open, including during incomplete installation.
mod checkpoint;
mod extension;
mod parts;
mod resume;
mod spill;
mod transfer;
use crate::archive::Scratch;
use crate::enrollment::replica::{ReplicaEnrollment, Role};
use crate::manifest::{Manifest, MANIFEST_NAME};
use crate::media::{read_all, FusedMedia};
use crate::recovery::{find_indexes, load_pages, repair_tail, scan::scan_to};
use crate::wal::{Segment, WalLog};
use crate::{
    BlobCharges, BlobStore, DirectoryMode, Error, Media, PageRef, PagedNodeStore, RecoveredRecord,
    RecoveryReader, ReplicaBinding, ReplicaConfig, ReplicaPoint, Store, StoreConfig, StoreSource,
    VerifiedChain,
};
pub use parts::REPLICA_PART_BYTES;
pub use resume::{HeldParts, ReplicaResume};
use std::sync::Arc;
pub use transfer::{ExportCursor, ReplicaTransfer};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReseedReason {
    Retired,
    Diverged,
}

pub struct ReplicaStore {
    media: Arc<FusedMedia>,
    open_wal: Option<crate::store::OpenWal>,
    replica_config: ReplicaConfig,
    records_since_checkpoint: usize,
    state: ReplicaEnrollment,
    received: Option<ReplicaPoint>,
    /// The offer whose parts are staging, until a publish supersedes it.
    staging: Option<ReplicaResume>,
    manifest: Manifest,
    pages: PagedNodeStore,
    blobs: BlobStore,
    wal: Option<WalLog>,
}
impl ReplicaStore {
    pub fn open(
        source: StoreSource,
        config: StoreConfig,
        binding: ReplicaBinding,
    ) -> Result<(Self, Vec<RecoveredRecord>), Error> {
        // A source and a same-Home copy must not alias cache keys.
        let home = config.home;
        let replica_config = config.replica();
        let mut config = config;
        config.pool = None;
        let crate::store::Opening {
            media,
            pending: (manifest, state),
            pages,
            blobs,
            repairs,
            open_wal,
        } = Store::recovered(source, &config, |media, mode| {
            Self::enroll(media, mode, home, binding)
        })?;
        for repair in repairs {
            repair.apply(media.as_ref())?;
        }
        let mut store = Self {
            media,
            open_wal: Some(open_wal),
            replica_config,
            records_since_checkpoint: 0,
            state,
            received: None,
            staging: None,
            manifest,
            pages,
            blobs,
            wal: None,
        };
        let records = if state.role == Role::InstallingReplica {
            Vec::new()
        } else {
            store.restart()?
        };
        store.sweep_staging()?;
        store.received = store.point();
        Ok((store, records))
    }

    fn enroll(
        media: &FusedMedia,
        mode: Option<DirectoryMode>,
        home: worth_id::HomeId,
        binding: ReplicaBinding,
    ) -> Result<
        (
            (Manifest, ReplicaEnrollment),
            crate::pages::PageTable,
            crate::store::OpenEpoch,
        ),
        Error,
    > {
        let manifest = if media.stat(MANIFEST_NAME)?.is_some() {
            if mode == Some(DirectoryMode::CreateOnly) {
                return Err(Error::DirectoryOccupied);
            }
            Manifest::decode(&read_all(media, MANIFEST_NAME)?)?
        } else {
            if mode == Some(DirectoryMode::ExistingOnly) || !media.list("")?.is_empty() {
                return Err(Error::ReplicaRole);
            }
            let mut m = Manifest::fresh(home);
            m.replica = Some(ReplicaEnrollment {
                binding,
                role: Role::InstallingReplica,
                base: ReplicaPoint::default(),
                durable: ReplicaPoint::default(),
                token: [0; 32],
            });
            media.atomic_replace(MANIFEST_NAME, &m.encode()?)?;
            m
        };
        let state = manifest
            .replica
            .filter(|s| s.binding == binding && manifest.home == home)
            .ok_or(Error::ReplicaRole)?;
        let table = load_pages(media, &manifest)?;
        let epoch = crate::store::OpenEpoch::Standalone(manifest.epoch);
        Ok(((manifest, state), table, epoch))
    }

    fn restart(&mut self) -> Result<Vec<RecoveredRecord>, Error> {
        let m = &self.manifest;
        let media = self.media.as_ref();
        let scan = scan_to(media, m, Some(m.durable_through))?;
        let stream = self.state.binding.stream(m.home);
        let mut point = self.state.base;
        for r in &scan.records {
            point = point.next(stream, r)?;
        }
        if point != self.state.durable {
            return Err(Error::ArchiveDiverged);
        }
        // Remove retired or uncommitted segments before recreating any empty tip.
        for &index in &scan.stale {
            media.remove(
                &Segment {
                    index,
                    first_lsn: 0,
                }
                .name(),
            )?;
        }
        for name in &find_indexes(media, m, None)?.unpublished {
            media.remove(name)?;
        }
        let (mut tip, _) = repair_tail(media, m.home, &scan)?;
        tip.ends = scan.ends;
        let open = self.open_wal.take().ok_or(Error::ReplicaRole)?;
        self.wal = Some(open(tip));
        self.records_since_checkpoint = scan.records.len();
        Ok(scan.records)
    }
    fn publish(&mut self, state: ReplicaEnrollment) -> Result<(), Error> {
        let mut next = self.manifest.clone();
        next.replica = Some(state);
        next.epoch = next.epoch.max(state.durable.epoch);
        next.durable_through = state.durable.lsn;
        self.media.atomic_replace(MANIFEST_NAME, &next.encode()?)?;
        self.manifest = next;
        self.state = state;
        self.staging = None;
        Ok(())
    }
    pub fn point(&self) -> Option<ReplicaPoint> {
        (self.state.role != Role::InstallingReplica).then_some(self.state.durable)
    }
    pub fn received(&self) -> Option<ReplicaPoint> {
        self.received
    }
    pub fn token(&self) -> [u8; 32] {
        self.state.token
    }
    pub fn reseed(&self) -> Option<ReseedReason> {
        match self.state.role {
            Role::InstallingReplica | Role::Replica => None,
            Role::Quarantined => Some(ReseedReason::Diverged),
            Role::Retired => Some(ReseedReason::Retired),
        }
    }
    pub fn retired(&mut self) -> Result<(), Error> {
        if self.state.role != Role::Replica {
            return Err(Error::ReplicaRole);
        }
        self.publish(ReplicaEnrollment {
            role: Role::Retired,
            ..self.state
        })
    }
    pub fn checkpoint(&self) -> (RecoveryReader, &[PageRef]) {
        (
            RecoveryReader::new(&self.manifest, &self.pages, &self.blobs),
            &self.manifest.roots,
        )
    }
    pub fn install<E: From<Error>>(
        &mut self,
        bytes: &[u8],
        token: [u8; 32],
        inspect: impl FnOnce(&VerifiedChain) -> Result<(), E>,
    ) -> Result<(), E> {
        if let Some((chain, point)) = self.unpack_base(bytes, token)? {
            inspect(&chain)?;
            self.install_checked(chain, point, token)?;
        }
        Ok(())
    }
    fn unpack_base(
        &mut self,
        bytes: &[u8],
        token: [u8; 32],
    ) -> Result<Option<(VerifiedChain, ReplicaPoint)>, Error> {
        let (kind, input) = transfer::open(bytes)?;
        if !matches!(kind, 1 | parts::BASE_PART) || self.reseed().is_some() {
            return Err(Error::ReplicaRole);
        }
        let limits = ReplicaTransfer::limits();
        let (chain, claimed) = if kind == parts::BASE_PART {
            let part = parts::Part::read(kind, input)?;
            if self.point().is_some() {
                if self.state.base == part.point {
                    return Ok(None);
                }
                return Err(self.diverged()?);
            }
            let Some(stream) = self.stage(&part, token)? else {
                return Ok(None);
            };
            let media: Arc<dyn Media> = self.media.clone();
            let scratch = Scratch::Media(&media, parts::STAGING_DIR);
            let target = (self.state.role == Role::InstallingReplica).then_some(&self.blobs);
            let chain = crate::BackupArchive::unpack_base_into(
                &mut stream.reader(),
                limits,
                scratch,
                target,
            )?;
            (chain, Some(part.point))
        } else {
            let target = (self.state.role == Role::InstallingReplica).then_some(&self.blobs);
            let chain = crate::BackupArchive::unpack_base_into(
                &mut input.rest(),
                limits,
                Scratch::Ram,
                target,
            )?;
            (chain, None)
        };
        let base = chain.base();
        let receipt = base.receipt();
        let cut = receipt.cut;
        if cut.home != self.manifest.home
            || cut.lineage != self.state.binding.lineage
            || cut.release != self.state.binding.release
            || cut.through == 0
        {
            return Err(Error::ReplicaRole);
        }
        let point = receipt.replica_point();
        if claimed.is_some_and(|claimed| claimed != point) {
            return Err(Error::ArchiveDiverged);
        }
        if self.point().is_some() {
            if self.state.base == point {
                return Ok(None);
            }
            return Err(self.diverged()?);
        }
        self.received = Some(point);
        Ok(Some((chain, point)))
    }
    fn install_checked(
        &mut self,
        chain: VerifiedChain,
        point: ReplicaPoint,
        token: [u8; 32],
    ) -> Result<(), Error> {
        let base = chain.base();
        let cut = base.receipt().cut;
        if !Arc::ptr_eq(&chain.blobs().inner, &self.blobs.inner) {
            chain
                .blobs()
                .copy_blobs(base.blobs().keys().copied(), &self.blobs)?;
        }
        let _pins = self.blobs.pin_charges(base.blobs())?;
        self.blobs.persist_index()?;
        let top = base.rehydrate(&self.pages, ReplicaTransfer::limits())?;
        let ckpt = self.pages.checkpoint(&[top], 1)?;
        self.manifest.roots = vec![top];
        self.manifest.page_index = 1;
        self.manifest.checkpoint_generation = cut.generation;
        self.manifest.checkpoint_lsn = cut.through;
        self.manifest.recovery_cut = cut.through;
        self.publish(ReplicaEnrollment {
            base: point,
            durable: point,
            token,
            role: Role::Replica,
            ..self.state
        })?;
        self.pages.published(0, ckpt)?;
        self.restart()?;
        Ok(())
    }
    fn diverged(&mut self) -> Result<Error, Error> {
        self.publish(ReplicaEnrollment {
            role: Role::Quarantined,
            ..self.state
        })?;
        Ok(Error::ArchiveDiverged)
    }
    /// Validate against the previous root before writing. Return the
    /// candidate only after both object custody and WAL publication.
    pub fn receive<T, E: From<Error>>(
        &mut self,
        bytes: &[u8],
        token: [u8; 32],
        validate: impl FnOnce(&RecoveredRecord) -> Result<(T, BlobCharges), E>,
    ) -> Result<Option<T>, E> {
        let Some(ext) = self.extension(bytes, token)? else {
            return Ok(None);
        };
        let (candidate, expected) = validate(&ext.record)?;
        if expected != ext.refs {
            return Err(Error::ArchiveDiverged.into());
        }
        self.commit_import(ext, token)?;
        Ok(Some(candidate))
    }
}
