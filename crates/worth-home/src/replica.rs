//! A follower has no Home, writer lane, action table or effects runner.
//! Only the import path can replace its (point, immutable root) pair.
mod grant;
use super::{
    backup, blob_gc::Reachability, checkpoint, declarations::Declarations, open::replay_prefix,
    Home, HomeConfig,
};
pub use grant::ReplicaGrant;
use std::sync::{Arc, Mutex, RwLock};
use worth_id::{BranchId, CommitId, HomeId};
use worth_relational::{DbRoot, Error, Pages, ReadView, Reader, Schema, MAIN};
use worth_store::{
    BackupRequest, BlobCharges, ExportCursor, PageRef, RecoveredRecord, ReplicaBinding,
    ReplicaPoint, ReplicaResume, ReplicaStore, ReplicaTransfer, ReseedReason, StoreSource,
};
use worth_value::Timestamp;

impl Home {
    /// Only the entire current, selected view may authorize delegation.
    pub fn shown_prefix(&self, view: &ReadView) -> Result<Option<u64>, Error> {
        if !view.at_head() || self.is_closing() {
            return Ok(None);
        }
        let Some(covered) = self.available_range()? else {
            return Ok(None);
        };
        let writer = self.writer()?;
        let last = self.last_lsn().get();
        Ok((writer.shown.is_empty()
            && covered.through() == last
            && view.observes_root(&self.root()?)
            && !self.is_closing())
        .then_some(last))
    }

    pub fn replica_base(
        &self,
        binding: ReplicaBinding,
        deployment: [u8; 32],
    ) -> Result<(ExportCursor, ReplicaTransfer), Error> {
        if binding.lineage != crate::inventory::recovery_lineage(self.store().home(), deployment) {
            return Err(worth_store::Error::ReplicaRole.into());
        }
        let request = BackupRequest {
            deployment,
            attempt: binding.channel,
            limits: ReplicaTransfer::limits(),
        };
        ExportCursor::base_part(self.store(), binding, request, |archive, request| {
            self.export(
                archive,
                request,
                binding.release,
                crate::inventory::Inventory::Replica,
                None,
            )
        })
    }

    pub fn replica_extension(
        &self,
        cursor: &mut ExportCursor,
    ) -> Result<Option<ReplicaTransfer>, Error> {
        let pass =
            worth_relational::admit::<worth_relational::PinSnapshotOp>(&self.shared.admission)?;
        let _held = self.hold(&pass, worth_relational::Role::PinnedSnapshot)?;
        let Some(covered) = self.available_range()? else {
            return Ok(None);
        };
        let root = self.writer()?.root.clone();
        pass.recheck(&self.shared.admission)?;
        covered.replica_extension_part(cursor, |r| {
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
    /// Checkpoint root published durably by `checkpoint_state` whose cold
    /// `open_manifest` has not yet completed; retained across `apply` retries.
    reopen_top: Option<PageRef>,
}
pub struct Replica {
    stream: Mutex<grant::Stream>,
    /// Latched: a follower clock set back never reopens an expired grant.
    clock: crate::clock::AuthorityClock,
    import: Mutex<Import>,
    published: RwLock<Option<Applied>>,
    schema: Schema,
    home: HomeId,
    workers: worth_exec::ExecutionRequestPolicy,
    limits: worth_relational::RelationalLimits,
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
        if binding.lineage != crate::inventory::recovery_lineage(config.home, deployment) {
            return Err(worth_store::Error::ReplicaRole.into());
        }
        let (store, records) = ReplicaStore::open(source, config.store(), binding)?;
        let received = store.point();
        let replica = Self {
            stream: Mutex::default(),
            workers: config.worker_pool().policy(),
            clock: crate::clock::AuthorityClock::recovered(config.clock, i64::MIN),
            import: Mutex::new(Import {
                store,
                pending: None,
                reopen_top: None,
            }),
            published: RwLock::default(),
            schema,
            home: config.home,
            limits: config.limits,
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
            &self.declarations,
            None,
        )?
        .ok_or(Error::Corrupt("missing replica base"))?;
        let mut refs = Reachability::backup(&base.0)?.retained.unwrap_or_default();
        let mut replay = replay_prefix(
            base,
            records,
            &self.schema,
            &self.declarations,
            true,
            Some(cut),
        )?;
        for (_, charges) in replay.charges {
            refs.extend(charges)
        }
        let (reader, _) = store.checkpoint();
        for (id, len) in refs {
            let bytes = reader.read_blob(id)?;
            if worth_id::usize_to_u64(bytes.len()) != len {
                return Err(Error::Corrupt("replica blob length"));
            }
        }
        replay.root.workers = Some(self.workers);
        replay.root.graph.limits = self.limits;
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
    /// What the source resumes from: the prefix held of an offer sent in
    /// parts, so it continues from the next part, else the durable point.
    pub fn resume(&self) -> Result<Option<ReplicaResume>, Error> {
        let import = self.import.lock().map_err(|_| Error::Poisoned)?;
        if import.pending.is_some() || import.store.reseed().is_some() {
            return Err(worth_store::Error::ReplicaRole.into());
        }
        Ok(import.store.resume()?)
    }
    pub fn retired(&self) -> Result<(), Error> {
        Ok(self
            .import
            .lock()
            .map_err(|_| Error::Poisoned)?
            .store
            .retired()?)
    }
    /// Receives one packet and returns the durable point: `None` until a
    /// base installs. A part of an offer sent in parts stages; only its last
    /// part moves the point.
    pub fn receive(&self, bytes: &[u8], token: [u8; 32]) -> Result<Option<ReplicaPoint>, Error> {
        let mut import = self.import.lock().map_err(|_| Error::Poisoned)?;
        let pending = import.pending.is_some();
        let store = &mut import.store;
        let candidate = if matches!(bytes.first(), Some(1 | 3)) {
            store.install(bytes, token, |chain| {
                backup::load_base(
                    chain.base(),
                    self.home,
                    self.deployment,
                    self.binding.release,
                    &self.schema,
                    (ReplicaTransfer::limits(), Some(chain.blobs())),
                )
                .map(drop)
            })?;
            match store.point() {
                Some(point)
                    if !pending
                        && self
                            .published
                            .read()
                            .map_err(|_| Error::Poisoned)?
                            .is_none() =>
                {
                    Some(self.rebuild(store, point, &[])?)
                }
                // A base part staged; the base is not installed yet.
                _ => None,
            }
        } else {
            let published = self.published.read().map_err(|_| Error::Poisoned)?;
            let prev = published.as_ref().ok_or(worth_store::Error::ReplicaRole)?;
            let next = store.receive(bytes, token, |r| {
                if pending {
                    return Err(worth_store::Error::ReplicaRole.into());
                }
                self.advance(prev, r)
            })?;
            next.map(|(root, clock)| Applied {
                point: store.point().unwrap_or(prev.point),
                root: Arc::new(root),
                clock,
            })
        };
        let point = store.point();
        if candidate.is_some() {
            import.pending = candidate;
        }
        Ok(point)
    }
    fn advance(
        &self,
        prev: &Applied,
        record: &RecoveredRecord,
    ) -> Result<((DbRoot, i64), BlobCharges), Error> {
        let mut replay = replay_prefix(
            ((*prev.root).clone(), prev.clock),
            std::slice::from_ref(record),
            &self.schema,
            &self.declarations,
            true,
            Some(prev.point.lsn()),
        )?;
        let (_, refs) = replay
            .charges
            .pop()
            .ok_or(Error::Corrupt("missing replica dependencies"))?;
        Ok(((replay.root, replay.clock), refs))
    }
    pub fn apply(&self) -> Result<(), Error> {
        let mut import = self.import.lock().map_err(|_| Error::Poisoned)?;
        if import.store.reseed().is_some() {
            return Err(worth_store::Error::ReplicaRole.into());
        }
        if let Some(pending) = import.pending.as_ref() {
            let mut ready = Applied {
                point: pending.point,
                root: Arc::clone(&pending.root),
                clock: pending.clock,
            };
            let declarations = &self.declarations;
            if import.reopen_top.is_none() && import.store.should_checkpoint() {
                let clock = ready.clock;
                let before_gen = import.store.checkpoint_generation();
                let mut flushed_top = None;
                let ckpt = import.store.checkpoint_state(|writer| {
                    let top = checkpoint::flush_replica(&ready.root, clock, declarations, writer)?;
                    flushed_top = Some(top);
                    Ok::<_, Error>(vec![top])
                });
                if import.store.checkpoint_generation() > before_gen {
                    import.reopen_top =
                        flushed_top.or_else(|| import.store.checkpoint().1.first().copied());
                }
                ckpt?;
            }
            if let Some(top) = import.reopen_top {
                let (reader, _) = import.store.checkpoint();
                let pages = Pages::recovering(reader);
                let opened = checkpoint::open_manifest(&pages, top, declarations, None)?;
                ready.root = Arc::new(DbRoot {
                    home_rows: opened.home_rows,
                    graph: worth_relational::CommitGraph {
                        limits: self.limits,
                        ..opened.graph
                    },
                    derived: opened.derived.into(),
                    pages,
                    _pin: Some(opened.pin),
                    ..(*ready.root).clone()
                });
            }
            *self.published.write().map_err(|_| Error::Poisoned)? = Some(ready);
            import.pending = None;
            import.reopen_top = None;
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
