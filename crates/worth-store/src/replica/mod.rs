//! Import-only ownership. Never return Store, writable pages or a blob
//! writer from this open, including during incomplete installation.
mod checkpoint;
mod pack;
pub use checkpoint::ReplicaPages;
mod source;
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
pub use source::MatchedPrefix;
use std::sync::Arc;
pub use transfer::{ReplicaStage, ReplicaTransfer};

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
        // Only importer-owned staging leases exist on this role.
        for lease in blobs.staged_leases() {
            blobs.abort_staged(lease)?;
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
        if let Some(end) = self.state.prepared
            && scan.last_lsn < end.lsn
            && scan.last_lsn > m.durable_through
        {
            scan = crate::recovery::scan::scan_to(media, m, Some(m.durable_through))?;
        }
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
            scan.records.retain(|r| r.lsn().get() <= m.durable_through);
            let segment = scan.chain.last().ok_or(Error::ArchiveDiverged)?;
            sync_full(media, &segment.name())?;
            media.sync_namespace(WAL_DIR)?;
        }
        for &index in scan.stale.iter().rev() {
            media.remove(&crate::wal::segment_name(index))?;
        }
        let (mut tip, _) = repair_tail(media, m.home, &scan)?;
        tip.ends = scan.ends;
        if let Some(wal) = &mut self.wal {
            wal.reset_tip(tip)
        } else {
            let open = self.open_wal.take().ok_or(Error::ReplicaRole)?;
            self.wal = Some(open(tip));
        }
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
        stage: ReplicaStage,
        bytes: &[u8],
        token: [u8; 32],
        validate: impl FnOnce(&[RecoveredRecord]) -> Result<(T, BlobCharges), E>,
        flush: impl FnOnce(&T, ReplicaPages) -> Result<PageRef, E>,
    ) -> Result<Option<T>, E> {
        let Some(ext) = self.extension(stage, bytes)? else {
            return Ok(None);
        };
        let (candidate, expected) = validate(&ext.records)?;
        if expected != ext.refs {
            return Err(Error::ArchiveDiverged.into());
        }
        self.commit_import(ext, token)?;
        self.compact(&candidate, flush)?;
        Ok(Some(candidate))
    }
    fn extension<'a>(
        &mut self,
        stage: ReplicaStage,
        bytes: &'a [u8],
    ) -> Result<Option<transfer::Extension<'a>>, Error> {
        if self.state.role != Role::Replica {
            return Err(Error::ReplicaRole);
        }
        let ext = transfer::Extension::decode(bytes, stage, self.manifest.home)?;
        if ext.point.lsn <= self.state.durable.lsn {
            if self.known_point(ext.point.lsn)? == ext.point {
                return Ok(None);
            }
            return Err(self.diverged()?);
        }
        if ext.previous.lsn != self.state.durable.lsn {
            return Err(Error::OutsideCoverage);
        }
        if ext.previous != self.state.durable || ext.point.epoch < self.manifest.epoch {
            return Err(self.diverged()?);
        }
        if let Some(prepared) = self.state.prepared {
            let mut at = ext.previous;
            for record in &ext.records {
                at = at.next(self.manifest.home, record)?;
                if at.lsn == prepared.lsn {
                    break;
                }
            }
            if at != prepared {
                return Err(self.diverged()?);
            }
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
        let _pins = self.blobs.pin_charges(&ext.refs)?;
        let prior = self.state.prepared.unwrap_or(ext.previous);
        // An in-process retry after a failed WAL sync cannot borrow the
        // prepared marker as proof of durability. Recovery must repair it.
        if self
            .wal
            .as_ref()
            .ok_or(Error::ReplicaRole)?
            .synced_through()
            != prior.lsn
        {
            return Err(Error::ReplicaRole);
        }
        if prior != ext.point {
            let skip =
                usize::try_from(prior.lsn - ext.previous.lsn).map_err(|_| Error::Exhausted)?;
            self.publish(ReplicaEnrollment {
                prepared: Some(ext.point),
                ..self.state
            })?;
            self.wal.as_ref().ok_or(Error::ReplicaRole)?.import(
                prior.lsn + 1,
                ext.frames.get(skip..).ok_or(Error::ArchiveDiverged)?,
            )?;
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
