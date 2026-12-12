//! Under the store lock, open the checkpoint manifest on
//! cold tree roots, replay only the WAL records after it through the same
//! apply the writer used, resume the authority clock from the latest
//! reading the checkpoint or a replayed record carries, then move to a new
//! incarnation so claims of the previous process are fenced off. Replay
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
    /// The incarnation this open runs as.
    pub incarnation: u64,
    /// The store's recovery epoch for this open.
    pub epoch: u32,
}

/// Bound the suffix added by repeated lost open replies. Checkpoint
/// before appending again so even an interrupted checkpoint cannot extend
/// this run. Ordinary edits and their checkpoint policy are independent.
const MAX_CONSECUTIVE_INCARNATIONS: usize = 128;

/// The accepted root and the facts needed to publish and report this open.
struct Rebuilt {
    root: DbRoot,
    clock: i64,
    last: u64,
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
    let mut charges = Vec::new();
    if archive_after.is_some()
        && let Some(base) = Reachability::backup(&root)?.retained
    {
        charges.push((0, base));
    }
    let Replay {
        root,
        clock,
        consecutive_incarnations,
    } = replay_prefix(
        (root, clock),
        records.iter().map(Ok),
        schema,
        declarations,
        from_checkpoint,
        archive_after.map(|_| 0),
        |lsn, refs| {
            charges.push((lsn, refs));
            Ok(())
        },
    )?;
    let last = records.last().map_or(0, |record| record.lsn().get());
    let incarnation = root
        .incarnation
        .get()
        .checked_add(1)
        .ok_or(Error::Corrupt("incarnation exhausted"))?;
    Ok(Rebuilt {
        root,
        clock,
        last,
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
}

pub(super) fn replay_prefix(
    (mut root, mut clock): (DbRoot, i64),
    records: impl Iterator<Item = Result<impl std::borrow::Borrow<RecoveredRecord>, worth_store::Error>>,
    schema: &Schema,
    declarations: Declarations,
    from_checkpoint: bool,
    archive_after: Option<u64>,
    mut charge: impl FnMut(u64, worth_store::BlobCharges) -> Result<(), Error>,
) -> Result<Replay, Error> {
    // A checkpoint binds its plain suffix. Otherwise the first record
    // must establish the binding before any mutation.
    let mut bound = from_checkpoint;
    let mut consecutive_incarnations = 0;
    for item in records {
        let item = item?;
        let record: &RecoveredRecord = std::borrow::Borrow::borrow(&item);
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
            charge(at.lsn, Reachability::suffix(&root, &logged.delta)?)?;
        }
    }
    // Every home needs MAIN, even when the checkpoint has no WAL suffix.
    root.reference(MAIN)?;

    Ok(Replay {
        root,
        clock,
        consecutive_incarnations,
    })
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
            last,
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
        let home = Self::assemble(store, schema, config, declarations, root, (last, clock))?;
        if checkpoint_before_open {
            // The checkpoint fence already compares this exact writer tip
            // with durable coverage. Defer only while the archive lags.
            match home.checkpoint() {
                Ok(_) | Err(Error::Store(worth_store::Error::ArchiveBehind)) => {}
                Err(error) => return Err(error),
            }
        }
        let pass = admit::<OpenOp>(&home.shared.admission)?;
        home.publish_home(&pass, LaneSet::none(), |_| {
            Ok::<_, Error>(Some((
                RootDelta::Incarnation {
                    number: incarnation,
                    declarations: declarations.binding,
                    bootstrap,
                },
                None,
            )))
        })?
        .into_result()?;
        let report = OpenReport {
            created: !from_checkpoint && replayed == 0,
            from_checkpoint,
            checkpoint_loads,
            replayed,
            incarnation,
            epoch: home.shared.store.epoch().get(),
        };
        Ok((home, report))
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
            declarations,
            schema,
            config,
            append_gate: Mutex::new(()),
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
