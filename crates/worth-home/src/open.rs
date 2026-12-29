//! Open cold checkpoint roots under the store lock. Replay the WAL suffix through normal
//! apply, including derived outputs and clock coverage, without rerunning user work.
//! Fence old claims immediately. Clean opens defer logging the incarnation to first write.

use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicBool, AtomicU64},
    sync::{Arc, Condvar, Mutex, RwLock},
};

mod snapshot;
use super::{
    blob_gc::Reachability, checkpoint::load, declarations::Declarations, lanes::LaneSet, Home,
    HomeConfig, Shared, Writer,
};
use crate::Error;
use worth_relational::{
    admit, apply, DbRoot, Genesis, InitialOwner, LogPosition, OpenOp, Pages, RootDelta, Schema,
    MAIN,
};
use worth_store::{
    DirectoryMode, Media, PageRef, RecoveredRecord, RecoveryReader, Store, StoreSource,
};

/// What opening found.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OpenReport {
    /// Whether this open created the home: the media held no checkpoint
    /// and no logged record of an earlier open.
    pub created: bool,
    /// Whether a checkpoint was opened.
    pub from_checkpoint: bool,
    /// Tree nodes loaded to open the checkpoint: zero, since only its manifest page is read.
    pub checkpoint_loads: u64,
    /// WAL records replayed after it.
    pub replayed: usize,
    /// The incarnation this open runs as: logged by the open, or, when
    /// deferred, by the first record it logs.
    pub incarnation: u64,
    /// The store's recovery epoch for this open, reserved with the
    /// incarnation's record when deferred.
    pub epoch: u32,
    /// Whether the open logged its incarnation itself. A clean image
    /// defers it, so the open writes nothing.
    pub writer_active: bool,
}

/// A clean open's incarnation, logged by its first record.
pub(crate) struct Opening {
    /// The recovered clock. A close that read no later time keeps nothing.
    pub(crate) clock: i64,
}

/// Bound the suffix added by repeated lost open replies. Checkpoint
/// before appending again so even an interrupted checkpoint cannot extend
/// this run. Ordinary edits and their checkpoint policy are independent.
const MAX_CONSECUTIVE_INCARNATIONS: usize = 128;

/// The accepted root and the facts needed to publish and report this open.
struct Rebuilt {
    root: DbRoot,
    clock: i64,
    from_checkpoint: bool,
    checkpoint_loads: u64,
    replayed: usize,
    incarnation: u64,
    charges: Vec<(u64, worth_store::BlobCharges)>,
    checkpoint_before_open: bool,
}

fn check_release(reader: &RecoveryReader, config: &HomeConfig) -> Result<(), Error> {
    if let Some((deployment, expected)) = reader.archive_release() {
        config.check_release(deployment, expected)?;
    }
    Ok(())
}

/// One checkpoint load and one pass over the scanned suffix. All format
/// and schema checks here run before the store reserves its next epoch.
fn rebuild(
    reader: RecoveryReader,
    roots: &[PageRef],
    records: &[RecoveredRecord],
    schema: &Schema,
    declarations: &Declarations,
    home: worth_id::HomeId,
) -> Result<Rebuilt, Error> {
    if roots.is_empty() && reader.checkpoint_lsn() != 0 {
        return Err(Error::Corrupt("incomplete child checkpoint"));
    }
    let archive_after = reader.archive_after();
    let pages = Pages::recovering(reader);
    let checkpointed = load(&pages, home, roots, declarations, None)?;
    let checkpoint_loads = pages.loads();
    let from_checkpoint = checkpointed.is_some();
    let (root, clock) = match checkpointed {
        Some((root, clock)) => (root, clock),
        None => (DbRoot::genesis(schema, home, &pages)?, i64::MIN),
    };
    let Replay {
        root,
        clock,
        consecutive_incarnations,
        charges,
    } = replay_prefix(
        (root, clock),
        records,
        schema,
        declarations,
        from_checkpoint,
        archive_after,
    )?;
    let incarnation = root
        .incarnation
        .get()
        .checked_add(1)
        .ok_or(Error::Corrupt("incarnation exhausted"))?;
    Ok(Rebuilt {
        root,
        clock,
        from_checkpoint,
        checkpoint_loads,
        replayed: records.len(),
        charges,
        checkpoint_before_open: consecutive_incarnations >= MAX_CONSECUTIVE_INCARNATIONS,
        incarnation,
    })
}

pub(super) struct Replay {
    pub(super) root: DbRoot,
    pub(super) clock: i64,
    consecutive_incarnations: usize,
    pub(super) charges: Vec<(u64, worth_store::BlobCharges)>,
}

pub(super) fn replay_prefix(
    (mut root, mut clock): (DbRoot, i64),
    records: &[RecoveredRecord],
    schema: &Schema,
    declarations: &Declarations,
    from_checkpoint: bool,
    archive_after: Option<u64>,
) -> Result<Replay, Error> {
    let mut charges = Vec::new();
    // A checkpoint binds its plain suffix. Otherwise the first record
    // must establish the binding before any mutation.
    let mut bound = from_checkpoint;
    let mut consecutive_incarnations = 0;
    for record in records {
        let logged = Reachability::logged(record.payload())?;
        if let RootDelta::Incarnation {
            relations,
            declarations: stored,
            bootstrap,
            ..
        } = &logged.delta
        {
            declarations.require(*stored, relations)?;
            if bound && bootstrap.is_some() {
                return Err(Error::Corrupt("owner enrollment after declaration binding"));
            }
            bound = true;
            consecutive_incarnations += 1;
        } else {
            if !bound {
                return Err(Error::Corrupt("WAL mutation before declaration binding"));
            }
            consecutive_incarnations = 0;
        }
        clock = clock.max(logged.clock);
        let at = LogPosition {
            lsn: record.lsn().get(),
            stamp: record.stamp(),
        };
        root = apply(&root, schema, &logged.delta, at, None)?;
        if archive_after.is_some_and(|after| at.lsn > after) {
            charges.push((at.lsn, Reachability::suffix(&root, &logged.delta)?));
        }
    }
    // Every home needs MAIN, even when the checkpoint has no WAL suffix.
    root.reference(MAIN)?;

    Ok(Replay {
        root,
        clock,
        consecutive_incarnations,
        charges,
    })
}

/// Whether the incarnation may wait for the first record: the store deferred its epoch, and no
/// branch reference holds what the incarnation retires (a gesture) or a close discards (a
/// memory-only branch). Claims of the previous process stay fenced: every cut decides on the new
/// incarnation, and deadline reads and the census already count it. Only references are read, so
/// a cold root loads nothing.
fn deferrable(
    store: &Store,
    root: &DbRoot,
    declarations: &Declarations,
    incarnation: u64,
) -> Result<bool, Error> {
    if store.epoch_reserved() || !root.reference(MAIN)?.is_live() {
        return Ok(false);
    }
    // The deferred incarnation must fit ahead of the first action.
    let policy = store.batching();
    if policy.max_batch_records() < 2 {
        return Ok(false);
    }
    let first = crate::publish::record(
        declarations.incarnation(incarnation, None),
        store.max_commit_bytes(),
    )?;
    Ok(first.bytes().len() <= policy.max_batch_bytes()
        && !root.branches.values().any(|reference| {
            reference.gesture.is_some()
                || reference.gesture_of.is_some()
                || reference.durability == worth_relational::DurabilityPolicy::MemoryOnly
        }))
}
impl Home {
    pub fn open(
        media: impl Media + 'static,
        schema: Schema,
        config: HomeConfig,
    ) -> Result<(Self, OpenReport), Error> {
        Self::open_shared(Arc::new(media), schema, config)
    }
    pub fn open_shared(
        media: Arc<dyn Media>,
        schema: Schema,
        config: HomeConfig,
    ) -> Result<(Self, OpenReport), Error> {
        Self::open_from(StoreSource::Shared(media), schema, config, None)
    }
    /// The schema is admitted before the source acquires the writer lock.
    /// The caller supplies configuration, never a set of Home writes.
    ///
    /// ```compile_fail,E0603
    /// use worth_relational::constraints::Genesis;
    /// let forged = Genesis(Vec::new());
    /// ```
    pub fn open_from(
        source: StoreSource,
        schema: Schema,
        config: HomeConfig,
        owner: Option<InitialOwner>,
    ) -> Result<(Self, OpenReport), Error> {
        let declarations = Declarations::installed(&schema)?;
        if owner.is_some()
            && !matches!(source, StoreSource::Directory(_, DirectoryMode::CreateOnly))
        {
            return Err(Error::InvalidInitialOwner(
                "requires a create-only directory",
            ));
        }
        let bootstrap = owner
            .map(|request| Genesis::enroll(&schema, request))
            .transpose()?;
        let (store, recovered) =
            Store::open_admitted(source, config.storage.clone(), |reader, roots, records| {
                check_release(&reader, &config)?;
                rebuild(reader, roots, records, &schema, &declarations, config.id())
            })?;
        let Rebuilt {
            root,
            clock,
            from_checkpoint,
            checkpoint_loads,
            replayed,
            incarnation,
            charges,
            checkpoint_before_open,
        } = recovered;
        for (lsn, refs) in charges {
            store.recover_archive_blobs(lsn, refs)?;
        }
        let deferred = !checkpoint_before_open
            && bootstrap.is_none()
            && deferrable(&store, &root, &declarations, incarnation)?;
        let home = Self::assemble(
            store,
            schema,
            config,
            declarations,
            (root, incarnation),
            clock,
        )?;
        if deferred {
            home.writer()?.opening = Some(Opening { clock });
        } else {
            home.publish_incarnation(incarnation, bootstrap, checkpoint_before_open)?;
        }
        let report = OpenReport {
            created: !from_checkpoint && replayed == 0,
            from_checkpoint,
            checkpoint_loads,
            replayed,
            incarnation,
            epoch: home.shared.store.epoch().get(),
            writer_active: !deferred,
        };
        Ok((home, report))
    }
    fn publish_incarnation(
        &self,
        number: u64,
        bootstrap: Option<Genesis>,
        checkpoint_before_open: bool,
    ) -> Result<(), Error> {
        if checkpoint_before_open {
            // The checkpoint fence already compares this exact writer tip
            // with durable coverage. Defer only while the archive lags.
            match self.checkpoint() {
                Ok(_) | Err(Error::Store(worth_store::Error::ArchiveBehind)) => {}
                Err(error) => return Err(error),
            }
        }
        let pass = admit::<OpenOp>(&self.shared.admission)?;
        self.publish_home(&pass, LaneSet::none(), |_, _| {
            Ok::<_, Error>(Some((
                self.shared.declarations.incarnation(number, bootstrap),
                None,
            )))
        })?
        .into_result()
        .map(drop)
    }
    pub(super) fn assemble(
        store: Store,
        schema: Schema,
        config: HomeConfig,
        declarations: Declarations,
        (mut root, incarnation): (DbRoot, u64),
        clock: i64,
    ) -> Result<Self, Error> {
        root.workers = Some(config.workers);
        root.graph.limits = config.limits;
        let pages = root.pages.clone();
        pages.activate(&store)?;
        let memo = config.memo;
        let shared = Shared {
            declarations,
            schema,
            incarnation,
            clock: super::clock::AuthorityClock::recovered(config.clock.clone(), clock),
            config,
            writer: Mutex::new(Writer {
                root: Arc::new(root.clone()),
                home_version: 0,
                shown: Default::default(),
                since_checkpoint: None,
                opening: None,
            }),
            group: Default::default(),
            shown: Condvar::new(),
            published: RwLock::new(Arc::new(root)),
            poisoned: AtomicBool::new(false),
            lanes: Default::default(),
            checkpointing: Mutex::new(()),
            reclaimed: Mutex::new(None),
            reconciliation: worth_signal::SharedWindow::new(
                std::num::NonZeroUsize::MIN.saturating_add(15),
            ),
            posture: worth_signal::SharedWindow::new(
                std::num::NonZeroUsize::MIN.saturating_add(63),
            ),
            transactions: worth_signal::SharedWindow::new(
                std::num::NonZeroUsize::MIN.saturating_add(1023),
            ),
            revisions: worth_signal::SharedWindow::new(
                std::num::NonZeroUsize::MIN.saturating_add(15),
            ),
            begun: AtomicU64::new(0),
            actions: RwLock::new(BTreeMap::new()),
            readings: Arc::new(Mutex::new(worth_relational::Readings::new(
                memo.graph_branches,
                memo.graph_positions,
            ))),
            live: Mutex::new(super::live::Live::default()),
            keyed: Default::default(),
            admission: Default::default(),
            pins: Default::default(),
            access: Default::default(),
            snapshot_authority: store.is_snapshot().then(Box::default),
            store,
        };
        Ok(Self {
            shared: Arc::new(shared),
        })
    }
}
