//! Under the store lock, open the checkpoint manifest on
//! cold tree roots, replay only the WAL records after it through the same
//! apply the writer used, resume the authority clock from the latest
//! reading the checkpoint or a replayed record carries, and fence old claims.
//! A clean checkpoint may defer publication until writer admission. Replay
//! runs no producer and no action: derived outputs are rows.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicI64, AtomicU64};
use std::sync::{Arc, Condvar, Mutex, RwLock};

use super::blob_gc::Reachability;
use worth_store::{
    DirectoryMode, Media, PageRef, RecoveredRecord, RecoveryReader, Store, StoreSource,
};

use super::checkpoint::load;
use super::declarations::Declarations;
use super::lanes::LaneSet;
use super::{Home, HomeConfig, Shared, Writer};
use crate::commit::{apply, DbRoot, LogPosition, RootDelta, MAIN};
use crate::constraints::{Genesis, InitialOwner};
use crate::lifecycle::{admit, OpenOp};
use crate::pages::Pages;
use crate::rows::RowSpace;
use crate::schema::Schema;
use crate::Error;

/// What opening found.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OpenReport {
    /// Whether this open created the home: the media held no checkpoint
    /// and no logged record of an earlier open.
    pub created: bool,
    /// Whether a checkpoint was opened.
    pub from_checkpoint: bool,
    /// Tree nodes loaded to open the checkpoint: zero, since only its
    /// manifest page is read.
    pub checkpoint_loads: u64,
    /// WAL records replayed after it.
    pub replayed: usize,
    /// Durable incarnation at admission. Until writer activation this
    /// describes the recovered checkpoint, shared by successive readers.
    pub incarnation: u64,
    /// Latest durably reserved epoch at admission.
    pub epoch: u32,
    /// Whether admission published a fresh incarnation and reserved its epoch.
    pub writer_active: bool,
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

/// One checkpoint load and one pass over the scanned suffix. All format
/// and schema checks here run before the store reserves its next epoch.
fn rebuild(
    reader: RecoveryReader,
    roots: &[PageRef],
    records: &[RecoveredRecord],
    schema: &Schema,
    declarations: Declarations,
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
    declarations: Declarations,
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
            declarations: stored,
            bootstrap,
            ..
        } = &logged.delta
        {
            declarations.require(*stored)?;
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

pub(super) struct Deferred {
    pub(super) clock: i64,
    prior: u64,
    activation: std::sync::OnceLock<Result<(), Error>>,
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
            Store::open_admitted(source, config.store(), |reader, roots, records| {
                if let Some((deployment, expected)) = reader.archive_release() {
                    config.check_release(deployment, expected)?;
                }
                rebuild(reader, roots, records, &schema, declarations, config.home)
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
        // The eager OpenOp checks this under the writer. A clean reader
        // must pass the same check before returning its first root.
        if !root.reference(MAIN)?.is_live() {
            return Err(Error::EffectPosture { branch: MAIN });
        }
        // Incarnation publication also retires abandoned gestures. Never
        // expose one. A speculative branch may also need a close-time delete.
        if !store.epoch_reserved()
            && root.branches.values().any(|r| {
                r.gesture.is_some()
                    || r.gesture_of.is_some()
                    || r.durability == crate::git::DurabilityPolicy::MemoryOnly
            })
        {
            store.reserve_epoch()?;
        }
        let last = store.last_lsn().get();
        let home = Self::assemble(store, schema, config, declarations, root, (last, clock))?;
        if checkpoint_before_open {
            // The checkpoint fence already compares this exact writer tip
            // with durable coverage. Defer only while the archive lags.
            match home.checkpoint() {
                Ok(_) | Err(Error::Store(worth_store::Error::ArchiveBehind)) => {}
                Err(error) => return Err(error),
            }
        }
        let writer_active = home.store().epoch_reserved();
        if writer_active {
            home.publish_incarnation(incarnation, bootstrap)?;
        }
        let report = OpenReport {
            created: !from_checkpoint && replayed == 0,
            from_checkpoint,
            checkpoint_loads,
            replayed,
            incarnation: home.root()?.incarnation.get(),
            writer_active,
            epoch: home.shared.store.epoch().get(),
        };
        Ok((home, report))
    }

    fn publish_incarnation(&self, number: u64, bootstrap: Option<Genesis>) -> Result<(), Error> {
        let pass = admit::<OpenOp>(&self.shared.admission)?;
        self.publish_home(&pass, LaneSet::none(), |_| {
            Ok::<_, Error>(Some((
                RootDelta::Incarnation {
                    number,
                    declarations: self.shared.declarations.binding,
                    bootstrap,
                },
                None,
            )))
        })?
        .into_result()
        .map(drop)
    }

    /// No flight in a root pinned before activation belongs to this
    /// process. Judge the root itself, even if a writer has since started.
    pub(super) fn owns_flights(&self, root: &DbRoot) -> bool {
        self.shared
            .deferred
            .as_ref()
            .is_none_or(|d| d.prior != root.incarnation.get())
    }

    /// The latch covers the whole durable publication, including the
    /// interval when group commit releases the home writer for the sync.
    pub(super) fn activate_writer(&self) -> Result<(), Error> {
        if let Some(deferred) = &self.shared.deferred {
            deferred
                .activation
                .get_or_init(|| {
                    let next = deferred
                        .prior
                        .checked_add(1)
                        .ok_or(Error::Corrupt("incarnation exhausted"))?;
                    self.publish_incarnation(next, None)
                })
                .clone()?;
        }
        Ok(())
    }

    pub(super) fn assemble(
        store: Store,
        schema: Schema,
        config: HomeConfig,
        declarations: Declarations,
        root: DbRoot,
        (last, clock): (u64, i64),
    ) -> Result<Self, Error> {
        let pages = root.pages.clone();
        pages.activate(&store)?;
        let shared = Shared {
            deferred: (!store.epoch_reserved()).then(|| Deferred {
                prior: root.incarnation.get(),
                clock,
                activation: Default::default(),
            }),
            declarations,
            schema,
            config,
            writer: Mutex::new(Writer {
                root: Arc::new(root.clone()),
                home_version: 0,
                shown: Default::default(),
                poisoned: false,
                since_checkpoint: None,
            }),
            group: Default::default(),
            shown: Condvar::new(),
            published: RwLock::new(Arc::new(root)),
            synced: AtomicU64::new(last),
            latest: AtomicI64::new(clock),
            lanes: Default::default(),
            checkpointing: Mutex::new(()),
            reconciliation: Default::default(),
            posture: Default::default(),
            begun: AtomicU64::new(0),
            actions: RwLock::new(BTreeMap::new()),
            live: Mutex::new(super::live::Live::default()),
            volatile: RwLock::new((RowSpace::new(&pages), 0)),
            keyed: Default::default(),
            admission: Default::default(),
            pins: Default::default(),
            access: Default::default(),
            store,
        };
        Ok(Self {
            shared: Arc::new(shared),
        })
    }
}
