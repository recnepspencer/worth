//! A follower has no Home, writer lane, action table or effects runner.
//! Only the import path can replace its (point, immutable root) pair.
mod grant;
use super::{
    backup, blob_gc::Reachability, checkpoint, declarations::Declarations, open::replay_prefix,
    Home, HomeConfig,
};
use crate::{commit::DbRoot, pages::Pages, Error, ReadView, Reader, Schema, MAIN};
pub use grant::ReplicaGrant;
use std::sync::{Arc, Mutex, RwLock};
use worth_id::{BranchId, CommitId, HomeId};
use worth_store::{
    BackupRequest, BlobCharges, MatchedPrefix, RecoveredRecord, ReplicaBinding, ReplicaPoint,
    ReplicaStore, ReplicaTransfer, ReseedReason, StoreSource,
};
use worth_value::Timestamp;

impl Home {
    /// A view of a partially shown group cannot authorize a remote read.
    pub fn shown_prefix(
        &self,
        view: &ReadView,
        applied: MatchedPrefix,
    ) -> Result<Option<MatchedPrefix>, Error> {
        let writer = self.writer()?;
        let last = self.store().last_lsn().get();
        if !writer.shown.is_empty()
            || !Arc::ptr_eq(&self.root()?, &view.root)
            || last != self.store().durable_lsn()
            || last != applied.point().lsn()
        {
            return Ok(None);
        }
        Ok(Some(self.store().match_replica(applied.point())?))
    }
    pub fn replica_transfer(
        &self,
        binding: ReplicaBinding,
        deployment: [u8; 32],
        after: Option<ReplicaPoint>,
    ) -> Result<Option<ReplicaTransfer>, Error> {
        self.shared
            .config
            .check_release(deployment, binding.release)?;
        if binding.lineage != backup::recovery_lineage(self.store().home(), deployment) {
            return Err(worth_store::Error::ReplicaRole.into());
        }
        if let Some(point) = after {
            let store = self.store();
            if point.lsn() == store.durable_lsn() && point.lsn() < store.last_lsn().get() {
                store.sync_replica_prefix(store.last_lsn().get())?;
            }
            store.replica_extension(point, |r| {
                let root = self.writer()?.root.clone();
                let logged = Reachability::logged(r.payload())?;
                // A historical tag may name a commit or page already pruned
                // from the checkpoint. Decode and integrity errors stay fatal.
                match Reachability::suffix(&root, &logged.delta) {
                    Err(
                        Error::UnknownCommit(_)
                        | Error::Store(
                            worth_store::Error::PageMissing { .. }
                            | worth_store::Error::BlobMissing { .. },
                        ),
                    ) if r.lsn().get() <= self.store().checkpoint_reader()?.checkpoint_lsn() => {
                        Err(worth_store::Error::OutsideCoverage.into())
                    }
                    result => result,
                }
            })
        } else {
            let request = BackupRequest {
                deployment,
                attempt: binding.channel,
                limits: ReplicaTransfer::limits(),
            };
            self.store()
                .replica_base(request, |archive, request| {
                    self.replica_base(archive, request, binding.release)
                })
                .map(Some)
        }
    }
}

struct Applied {
    point: ReplicaPoint,
    root: Arc<DbRoot>,
    clock: i64,
}
struct Import {
    store: ReplicaStore,
    pending: Option<Applied>,
}
pub struct Replica {
    stream: Mutex<grant::Stream>,
    clock: Arc<dyn worth_value::Clock>,
    import: Mutex<Import>,
    published: RwLock<Option<Applied>>,
    schema: Schema,
    home: HomeId,
    declarations: Declarations,
    deployment: [u8; 32],
    binding: ReplicaBinding,
}

// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReplicaStatus {
    pub received: Option<ReplicaPoint>,
    pub durable: Option<ReplicaPoint>,
    pub applied: Option<ReplicaPoint>,
    pub release: [u8; 32],
    pub reseed: Option<ReseedReason>,
    pub main_head: Option<CommitId>,
    pub authority_floor: Option<Timestamp>,
    pub incarnation: Option<u64>,
}

impl Replica {
    pub fn open(
        source: StoreSource,
        schema: Schema,
        config: HomeConfig,
        deployment: [u8; 32],
        binding: ReplicaBinding,
    ) -> Result<Self, Error> {
        let declarations = Declarations::installed(&schema)?;
        config.check_release(deployment, binding.release)?;
        if binding.lineage != backup::recovery_lineage(config.home, deployment) {
            return Err(worth_store::Error::ReplicaRole.into());
        }
        let (store, records) = ReplicaStore::open(source, config.store(), binding)?;
        let received = store.point();
        let replica = Self {
            stream: Mutex::default(),
            clock: config.clock,
            import: Mutex::new(Import {
                store,
                pending: None,
            }),
            published: RwLock::default(),
            schema,
            home: config.home,
            declarations,
            deployment,
            binding,
        };
        if let Some(point) = received {
            let import = replica.import.lock().map_err(|_| Error::Poisoned)?;
            let state = replica.rebuild(&import.store, point, &records)?;
            *replica.published.write().map_err(|_| Error::Poisoned)? = Some(state);
        }
        Ok(replica)
    }
    fn rebuild(
        &self,
        store: &ReplicaStore,
        point: ReplicaPoint,
        records: &[RecoveredRecord],
    ) -> Result<Applied, Error> {
        let (reader, roots) = store.checkpoint();
        let cut = reader.checkpoint_lsn();
        let base = checkpoint::load(
            &Pages::recovering(reader),
            self.home,
            roots,
            self.declarations,
            None,
        )?
        .ok_or(Error::Corrupt("missing replica base"))?;
        let mut refs = Reachability::backup(&base.0)?.retained.unwrap_or_default();
        let replay = replay_prefix(
            base,
            records.iter().map(Ok),
            &self.schema,
            self.declarations,
            true,
            Some(cut),
            |_, charges| {
                refs.extend(charges);
                Ok(())
            },
        )?;
        for (id, len) in refs {
            store.verify_blob(id, len)?;
        }
        Ok(Applied {
            root: Arc::new(replay.root),
            point,
            clock: replay.clock,
        })
    }
    pub fn status(&self) -> Result<ReplicaStatus, Error> {
        let import = self.import.lock().map_err(|_| Error::Poisoned)?;
        let published = self.published.read().map_err(|_| Error::Poisoned)?;
        let current = published.as_ref();
        Ok(ReplicaStatus {
            received: import.store.received(),
            durable: import.store.point(),
            applied: current.map(|p| p.point),
            release: self.binding.release,
            reseed: import.store.reseed(),
            main_head: current
                .map(|p| p.root.reference(MAIN).map(|r| r.head))
                .transpose()?,
            authority_floor: current.map(|p| Timestamp::from_unix_micros(p.clock)),
            incarnation: current.map(|p| p.root.incarnation.get()),
        })
    }
    pub fn resume(&self) -> Result<Option<(ReplicaPoint, [u8; 32])>, Error> {
        let import = self.import.lock().map_err(|_| Error::Poisoned)?;
        if import.store.reseed() == Some(ReseedReason::Retired) {
            return Ok(None);
        }
        let applied = self
            .published
            .read()
            .map_err(|_| Error::Poisoned)?
            .as_ref()
            .map(|p| p.point);
        if applied != import.store.point()
            || import.pending.is_some()
            || import.store.reseed().is_some()
        {
            return Err(worth_store::Error::ReplicaRole.into());
        }
        Ok(import.store.point().map(|p| (p, import.store.token())))
    }
    pub fn require_reseed(&self, reason: ReseedReason) -> Result<(), Error> {
        Ok(self
            .import
            .lock()
            .map_err(|_| Error::Poisoned)?
            .store
            .require_reseed(reason)?)
    }
    pub fn stage(&self, stage: &mut worth_store::ReplicaStage, bytes: &[u8]) -> Result<(), Error> {
        Ok(self
            .import
            .lock()
            .map_err(|_| Error::Poisoned)?
            .store
            .stage(stage, bytes)?)
    }
    pub fn receive(
        &self,
        stage: worth_store::ReplicaStage,
        bytes: &[u8],
        token: [u8; 32],
    ) -> Result<ReplicaPoint, Error> {
        let mut import = self.import.lock().map_err(|_| Error::Poisoned)?;
        let pending = import.pending.is_some();
        let store = &mut import.store;
        let candidate = if stage.is_base() {
            let installing =
                store.point().is_none() || store.reseed() == Some(ReseedReason::Retired);
            store.install(stage, bytes, token, |chain| {
                backup::load_base(
                    chain.base(),
                    self.home,
                    self.deployment,
                    self.binding.release,
                    &self.schema,
                    (ReplicaTransfer::limits(), Some(chain.blobs().clone()), true),
                )
                .map(drop)
            })?;
            if installing && !pending {
                Some(self.rebuild(
                    store,
                    store.point().ok_or(Error::Corrupt("uninstalled replica"))?,
                    &[],
                )?)
            } else {
                None
            }
        } else {
            let published = self.published.read().map_err(|_| Error::Poisoned)?;
            let prev = published.as_ref().ok_or(worth_store::Error::ReplicaRole)?;
            let next = store.receive(
                stage,
                bytes,
                token,
                |r| {
                    if pending {
                        return Err(worth_store::Error::ReplicaRole.into());
                    }
                    self.advance(prev, r)
                },
                |(root, clock), pages| {
                    root.pages.flush_replica(pages, || {
                        let (body, links) =
                            checkpoint::flush(root, *clock, self.declarations, None)?;
                        root.pages.persist(&body, &links)
                    })
                },
            )?;
            let (reader, roots) = store.checkpoint();
            let next = if next.is_some() && reader.checkpoint_lsn() > prev.point.lsn() {
                Some(
                    checkpoint::load(
                        &Pages::recovering(reader),
                        self.home,
                        roots,
                        self.declarations,
                        None,
                    )?
                    .ok_or(Error::Corrupt("missing replica compaction"))?,
                )
            } else {
                next
            };
            next.map(|(root, clock)| Applied {
                point: store.point().unwrap_or(prev.point),
                root: Arc::new(root),
                clock,
            })
        };
        let point = store.point().ok_or(worth_store::Error::ReplicaRole)?;
        if candidate.is_some() {
            import.pending = candidate;
        }
        Ok(point)
    }
    fn advance(
        &self,
        prev: &Applied,
        records: &[RecoveredRecord],
    ) -> Result<((DbRoot, i64), BlobCharges), Error> {
        let mut refs = BlobCharges::new();
        let replay = replay_prefix(
            ((*prev.root).clone(), prev.clock),
            records.iter().map(Ok),
            &self.schema,
            self.declarations,
            true,
            Some(prev.point.lsn()),
            |_, charges| {
                refs.extend(charges);
                Ok(())
            },
        )?;
        Ok(((replay.root, replay.clock), refs))
    }
    pub fn apply(&self) -> Result<(), Error> {
        let mut import = self.import.lock().map_err(|_| Error::Poisoned)?;
        if import.store.reseed().is_some() {
            return Err(worth_store::Error::ReplicaRole.into());
        }
        if let Some(next) = import.pending.take() {
            *self.published.write().map_err(|_| Error::Poisoned)? = Some(next);
        }
        Ok(())
    }
    fn admitted_view(
        &self,
        point: ReplicaPoint,
        branch: BranchId,
        reader: Reader,
        at: Timestamp,
    ) -> Result<ReadView, Error> {
        let import = self.import.lock().map_err(|_| Error::Poisoned)?;
        if import.store.reseed().is_some() {
            return Err(worth_store::Error::ReplicaRole.into());
        }
        let published = self.published.read().map_err(|_| Error::Poisoned)?;
        let current = published
            .as_ref()
            .filter(|p| p.point == point && p.clock <= at.unix_micros())
            .ok_or(worth_store::Error::OutsideCoverage)?;
        ReadView::at(
            self.schema.clone(),
            current.root.clone(),
            reader.on(branch, at),
            None,
        )
    }
}
