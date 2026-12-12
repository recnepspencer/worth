//! Import-only ownership. Never return Store, writable pages or a blob
//! writer from this open, including during incomplete installation.
mod transfer;
use crate::enrollment::replica::{ReplicaEnrollment, Role};
use crate::manifest::{Manifest, MANIFEST_NAME};
use crate::media::{read_all, sync_full, FusedMedia};
use crate::recovery::{load_pages, repair_tail, scan::scan};
use crate::wal::{WalLog, WAL_DIR};
use crate::{
    BlobCharges, BlobStore, DirectoryMode, Error, Media, PageRef, PagedNodeStore, RecoveredRecord,
    RecoveryReader, ReplicaBinding, ReplicaPoint, Store, StoreConfig, StoreSource, VerifiedChain,
};
use std::sync::Arc;
pub use transfer::{MatchedPrefix, ReplicaTransfer};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReseedReason {
    Retired,
    Diverged,
}

pub struct ReplicaStore {
    media: Arc<FusedMedia>,
    open_wal: Option<crate::store::OpenWal>,
    state: ReplicaEnrollment,
    received: Option<ReplicaPoint>,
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
            state,
            received: None,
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
        store.received = store.state.prepared.or(store.point());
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
                prepared: None,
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
        let mut scan = scan(media, m)?;
        let mut point = self.state.base;
        for r in &scan.records {
            point = point.next(m.home, r)?;
            if point.lsn == m.durable_through && point != self.state.durable {
                return Err(Error::ArchiveDiverged);
            }
        }
        let complete = point != self.state.durable;
        if complete {
            if self.state.prepared != Some(point) {
                return Err(Error::ArchiveDiverged);
            }
            // Preserve the physical tail, but replay only certified records.
            // A fresh delivery must confirm this exact successor.
            scan.records.pop();
            let segment = scan.chain.last().ok_or(Error::ArchiveDiverged)?;
            sync_full(media, &segment.name())?;
            media.sync_namespace(WAL_DIR)?;
        }
        let (mut tip, _) = repair_tail(media, m.home, &scan)?;
        tip.ends = scan.ends;
        let open = self.open_wal.take().ok_or(Error::ReplicaRole)?;
        self.wal = Some(open(tip));
        if !complete && self.state.prepared.is_some() {
            self.publish(ReplicaEnrollment {
                prepared: None,
                ..self.state
            })?;
        }
        Ok(scan.records)
    }
    fn publish(&mut self, state: ReplicaEnrollment) -> Result<(), Error> {
        let mut next = self.manifest.clone();
        next.replica = Some(state);
        next.epoch = next
            .epoch
            .max(state.prepared.map_or(state.durable.epoch, |p| p.epoch));
        next.durable_through = state.durable.lsn;
        self.media.atomic_replace(MANIFEST_NAME, &next.encode()?)?;
        self.manifest = next;
        self.state = state;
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
    pub fn require_reseed(&mut self, reason: ReseedReason) -> Result<(), Error> {
        if self.state.role != Role::Replica {
            return Err(Error::ReplicaRole);
        }
        self.publish(ReplicaEnrollment {
            role: match reason {
                ReseedReason::Retired => Role::Retired,
                ReseedReason::Diverged => Role::Quarantined,
            },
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
        if let Some((chain, point)) = self.base(bytes)? {
            inspect(&chain)?;
            self.install_checked(chain, point, token)?;
        }
        Ok(())
    }
    fn base(&mut self, bytes: &[u8]) -> Result<Option<(VerifiedChain, ReplicaPoint)>, Error> {
        let (kind, input) = transfer::open(bytes)?;
        if kind != 1 || self.reseed().is_some() {
            return Err(Error::ReplicaRole);
        }
        let (chain, point) = transfer::unpack(input)?;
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
        for &id in base.blobs().keys() {
            let mut writer = self.blobs.writer()?;
            chain
                .blobs()
                .reader(id)?
                .visit_chunks(|bytes| writer.push(bytes))?;
            if writer.commit()? != id {
                return Err(Error::ArchiveDiverged);
            }
        }
        let _pins = self.blobs.pin_charges(base.blobs())?;
        self.blobs.persist_index()?;
        let top = base.rehydrate(&self.pages, ReplicaTransfer::limits())?;
        self.pages.checkpoint(&[top], 1)?;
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
        self.pages.published(0)?;
        self.restart()?;
        Ok(())
    }
    fn diverged(&mut self) -> Result<Error, Error> {
        self.require_reseed(ReseedReason::Diverged)?;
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
        let Some(ext) = self.extension(bytes)? else {
            return Ok(None);
        };
        let (candidate, expected) = validate(&ext.record)?;
        if expected != ext.refs {
            return Err(Error::ArchiveDiverged.into());
        }
        self.commit_import(ext, token)?;
        Ok(Some(candidate))
    }
    fn extension<'a>(&mut self, bytes: &'a [u8]) -> Result<Option<transfer::Extension<'a>>, Error> {
        let (kind, input) = transfer::open(bytes)?;
        if kind != 2 || self.state.role != Role::Replica {
            return Err(Error::ReplicaRole);
        }
        let ext = transfer::Extension::decode(input, self.manifest.home)?;
        if ext.point.lsn <= self.state.durable.lsn {
            if self.known_point(ext.point.lsn)? == ext.point {
                return Ok(None);
            }
            return Err(self.diverged()?);
        }
        if ext.previous.lsn != self.state.durable.lsn {
            return Err(Error::OutsideCoverage);
        }
        if ext.previous != self.state.durable
            || ext.point.epoch < self.manifest.epoch
            || self.state.prepared.is_some_and(|p| p != ext.point)
        {
            return Err(self.diverged()?);
        }
        self.received = Some(ext.point);
        Ok(Some(ext))
    }
    // Historical retries are rare. Recompute their chain instead of keeping
    // a second index of every received digest in memory.
    fn known_point(&self, lsn: u64) -> Result<ReplicaPoint, Error> {
        if self.state.durable.lsn == lsn {
            return Ok(self.state.durable);
        }
        let mut point = self.state.base;
        let home = self.manifest.home;
        for r in scan(self.media.as_ref(), &self.manifest)?.records {
            if point.lsn >= lsn {
                break;
            }
            point = point.next(home, &r)?;
        }
        if point.lsn != lsn {
            return Err(Error::OutsideCoverage);
        }
        Ok(point)
    }
    fn commit_import(
        &mut self,
        ext: transfer::Extension<'_>,
        token: [u8; 32],
    ) -> Result<(), Error> {
        for (id, bytes) in ext.objects {
            if self.blobs.put(bytes)? != id {
                return Err(Error::ArchiveDiverged);
            }
        }
        let _pins = self.blobs.pin_charges(&ext.refs)?;
        if self.state.prepared.is_some() {
            // Only a complete WAL tail recovered above can skip the append.
            if self
                .wal
                .as_ref()
                .ok_or(Error::ReplicaRole)?
                .synced_through()
                != ext.point.lsn
            {
                return Err(Error::ReplicaRole);
            }
        } else {
            self.publish(ReplicaEnrollment {
                prepared: Some(ext.point),
                ..self.state
            })?;
            self.wal
                .as_ref()
                .ok_or(Error::ReplicaRole)?
                .import(ext.point.lsn, ext.frame)?;
        }
        self.publish(ReplicaEnrollment {
            prepared: None,
            durable: ext.point,
            token,
            ..self.state
        })?;
        Ok(())
    }
}
