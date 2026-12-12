//! Opening a home: open the store, open its checkpoint's manifest page on
//! cold tree roots, replay only the WAL records after it through the same
//! apply the writer used, resume the authority clock from the latest
//! reading the checkpoint or a replayed record carries, then move to a new
//! incarnation so claims of the previous process are fenced off. Replay
//! runs no producer and no action: derived outputs are rows.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicI64, AtomicU64};
use std::sync::{Arc, Condvar, Mutex, RwLock};

use worth_store::{Media, Store};
use worth_value::{decode_admitted, DecodeBudget};

use super::checkpoint::load;
use super::declarations::Declarations;
use super::lanes::LaneSet;
use super::{Home, HomeConfig, Shared, Writer};
use crate::commit::{apply, DbRoot, LogPosition, LoggedDelta, RootDelta};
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
        let declarations = Declarations::installed(&schema)?;
        let (store, recovery) = Store::open_shared(media, config.store())?;
        let pages = Pages::with_blobs(store.pages().clone(), store.blobs().clone());
        let checkpointed = load(&store, &pages, config.home, recovery.roots(), declarations)?;
        let checkpoint_loads = pages.loads();
        let from_checkpoint = checkpointed.is_some();
        let records = recovery.into_records();
        let created = !from_checkpoint && records.is_empty();
        let (mut root, mut clock) = match checkpointed {
            Some((root, clock)) => (root, clock),
            None => (DbRoot::genesis(&schema, config.home, &pages)?, i64::MIN),
        };
        // A checkpoint binds its plain suffix. Without one only an
        // incarnation may precede the first mutation.
        let mut bound = from_checkpoint;
        for record in &records {
            let logged: LoggedDelta = decode_admitted(record.payload(), DecodeBudget::STORED)?;
            if let RootDelta::Incarnation {
                declarations: stored,
                ..
            } = &logged.delta
            {
                declarations.require(*stored)?;
                bound = true;
            } else if !bound {
                return Err(Error::Corrupt("WAL mutation before declaration binding"));
            }
            clock = clock.max(logged.clock);
            let at = LogPosition {
                lsn: record.lsn().get(),
                stamp: record.stamp(),
            };
            root = apply(&root, &schema, &logged.delta, at, None)?;
        }
        let last = records.last().map_or(0, |record| record.lsn().get());
        let incarnation = root.incarnation.get() + 1;
        let shared = Shared {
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
            store,
        };
        let home = Self {
            shared: Arc::new(shared),
        };
        let pass = admit::<OpenOp>(&home.shared.admission)?;
        home.publish_home(&pass, &LaneSet::none(), |_| {
            Ok::<_, Error>(Some((
                RootDelta::Incarnation {
                    number: incarnation,
                    declarations: declarations.0,
                },
                None,
            )))
        })?
        .into_result()?;
        let report = OpenReport {
            created,
            from_checkpoint,
            checkpoint_loads,
            replayed: records.len(),
            incarnation,
            epoch: home.shared.store.epoch().get(),
        };
        Ok((home, report))
    }
}
