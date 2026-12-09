//! The home: one store, one published root, one writer fence. Every
//! mutation — commits, branch movements, effect transitions, schedule
//! frontiers — is a typed root delta that goes through [`publish`], the
//! same apply recovery replays.

mod checkpoint;
mod close;
mod config;
mod deleted;
mod driving;
mod effects;
mod git;
mod keyed;
mod live;
mod memo;
mod merging;
mod noted;
mod open;
mod publish;
mod replay;
mod schedules;
mod transition;
mod volatile;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};

use worth_authz::Audience;
use worth_id::{BranchId, EntityId, TableId};
use worth_store::Store;
use worth_value::Timestamp;

use crate::commit::CommitStage;
use crate::commit::{seal, DbRoot, Tx};
use crate::git::{BranchRef, ExpectedHeadToken};
use crate::rows::{RowKey, RowSpace, SystemCluster, PRESENCE};
use crate::schema::Schema;
use crate::time::Occurrence;
use crate::view::ReadView;
use crate::Error;

pub(crate) use close::Holder;
pub use close::HolderCensus;
use close::{Admission, Role};
pub use config::HomeConfig;
pub use driving::DriveReport;
pub use keyed::{KeyedOutcome, KeyedRun};
pub use live::{LiveChange, Subscription};
pub use memo::{MemoRequest, MemoTag, Reproducibility};
pub use merging::{MergeOptions, MergePreview};
pub use noted::{ForkPlan, ForkProtection, RecordWrites};
pub use open::OpenReport;
pub use publish::{CommitOutcome, Receipt};
pub use replay::CommitNote;
pub use schedules::Fired;

/// An action a schedule runs when it fires.
pub(crate) type Action = Arc<dyn Fn(&mut Tx, &Occurrence) -> Result<(), Error> + Send + Sync>;

pub(crate) struct Writer {
    pub(crate) root: Arc<DbRoot>,
    /// The newest record any durable branch or home row is waiting on.
    pub(crate) need_sync: u64,
    pub(crate) poisoned: bool,
}

pub(crate) struct Shared {
    pub(crate) schema: Schema,
    pub(crate) store: Store,
    pub(crate) config: HomeConfig,
    pub(crate) writer: Mutex<Writer>,
    /// The root readers see and the LSN it reflects.
    pub(crate) published: RwLock<(Arc<DbRoot>, u64)>,
    pub(crate) synced: AtomicU64,
    /// Transactions begun, the nonce of the next.
    pub(crate) begun: AtomicU64,
    pub(crate) actions: RwLock<BTreeMap<u64, Action>>,
    pub(crate) live: Mutex<live::Live>,
    /// Observed channels and their sequence; never logged.
    pub(crate) volatile: RwLock<(RowSpace, u64)>,
    /// Keyed runs executing now.
    pub(crate) keyed: keyed::InFlight,
    /// The close fence and the counts of sessions and snapshots.
    pub(crate) admission: Arc<Admission>,
}

/// The two entity ids a 32-byte key splits into, for row keys.
fn key_entities(key: [u8; 32]) -> (EntityId, EntityId) {
    let entity = |half: &[u8]| {
        let word = |range: std::ops::Range<usize>| {
            half[range]
                .iter()
                .rev()
                .fold(0u64, |acc, byte| acc << 8 | u64::from(*byte))
        };
        EntityId::new(
            TableId::new(word(0..4) as u32),
            word(4..12),
            word(12..16) as u32,
        )
    };
    (entity(&key[..16]), entity(&key[16..]))
}

/// The branch row recording that the action keyed `key` was applied.
fn receipt_key(key: [u8; 32]) -> RowKey {
    let (entity, item) = key_entities(key);
    RowKey::system(SystemCluster::Receipts, entity, PRESENCE).with_item(item)
}

/// One open home. Cheap to clone; every clone shares the same store and
/// root.
#[derive(Clone)]
pub struct Home {
    pub(crate) shared: Arc<Shared>,
}

impl Home {
    /// The single writer, refused once a lost WAL append poisoned it: no
    /// publish, checkpoint or fork may build on a root the WAL may not hold.
    /// Maintenance under the lock (checkpoint, close, environment fork)
    /// takes it here; a publication enters through
    /// [`enter_writer`](Self::enter_writer), past the close fence.
    pub(crate) fn writer(&self) -> Result<MutexGuard<'_, Writer>, Error> {
        let writer = self.shared.writer.lock().map_err(|_| Error::Poisoned)?;
        if writer.poisoned {
            return Err(Error::Poisoned);
        }
        Ok(writer)
    }

    /// The root readers see now.
    pub(crate) fn root(&self) -> Result<Arc<DbRoot>, Error> {
        Ok(self
            .shared
            .published
            .read()
            .map_err(|_| Error::Poisoned)?
            .0
            .clone())
    }

    pub(crate) fn now(&self) -> Result<Timestamp, Error> {
        Ok(self.shared.config.clock.wall()?)
    }

    /// The home's clock now: the instant grant validity windows, live
    /// delivery cutoffs and schedules are decided against.
    pub fn clock(&self) -> Result<Timestamp, Error> {
        self.now()
    }

    pub fn schema(&self) -> &Schema {
        &self.shared.schema
    }

    /// The store under this home, for its counters, blobs and pages.
    pub fn store(&self) -> &Store {
        &self.shared.store
    }

    pub fn branch(&self, branch: BranchId) -> Result<BranchRef, Error> {
        Ok(*self.root()?.reference(branch)?)
    }

    /// The token expecting `branch`'s current head in this home, for
    /// [`Home::commit_expected`].
    pub fn expected_head(&self, branch: BranchId) -> Result<ExpectedHeadToken, Error> {
        let root = self.root()?;
        Ok(root.reference(branch)?.token(root.home))
    }

    pub fn branches(&self) -> Result<Vec<BranchRef>, Error> {
        Ok(self.root()?.branches.values().copied().collect())
    }

    /// Starts an unauthenticated action on `branch`'s current head.
    pub fn begin(&self, branch: BranchId) -> Result<Tx, Error> {
        let held = self.hold(Role::Session)?;
        let mut tx = Tx::new(
            self.shared.schema.clone(),
            self.root()?,
            branch,
            None,
            self.shared.begun.fetch_add(1, Ordering::Relaxed),
        )?;
        tx.held = Some(held);
        Ok(tx)
    }

    /// Starts an action by `principal`; its writes are admitted by the
    /// branch's ReBAC policy at commit.
    pub fn begin_as(&self, branch: BranchId, principal: EntityId) -> Result<Tx, Error> {
        let held = self.hold(Role::Session)?;
        let audience = Audience::new(principal, branch, self.now()?);
        let mut tx = Tx::new(
            self.shared.schema.clone(),
            self.root()?,
            branch,
            Some(audience),
            self.shared.begun.fetch_add(1, Ordering::Relaxed),
        )?;
        tx.held = Some(held);
        Ok(tx)
    }

    /// Seals `tx` off the writer lock, then admits it through the fence.
    pub fn commit(&self, tx: Tx) -> CommitOutcome {
        self.commit_checked(tx, |_| Ok(()))
    }

    /// [`commit`](Self::commit), publishing only if `check` holds of the
    /// root it would publish onto. The transaction's session stays counted
    /// until the publication is decided, so a close never seals between
    /// the two.
    pub(crate) fn commit_checked(
        &self,
        mut tx: Tx,
        check: impl FnOnce(&crate::commit::DbRoot) -> Result<(), Error>,
    ) -> CommitOutcome {
        let _session = tx.held.take();
        if let Err(closed) = self.admit() {
            return CommitOutcome::ProvenNoEffect(closed);
        }
        match seal(tx, self.shared.config.workers, self.shared.store.blobs()) {
            Ok(prepared) => {
                let (derived, affected) = (prepared.derived, prepared.affected);
                let mut stages = prepared.stages.clone();
                let admitted = |root: &crate::commit::DbRoot| {
                    check(root)?;
                    crate::commit::admit(root, prepared)
                };
                match self.publish(admitted) {
                    CommitOutcome::Committed(mut receipt) => {
                        stages.push(CommitStage::CompareAndSwapRoot);
                        (receipt.derived, receipt.stages, receipt.affected) =
                            (derived, stages, affected);
                        CommitOutcome::Committed(receipt)
                    }
                    other => other,
                }
            }
            Err(refused) => CommitOutcome::ProvenNoEffect(refused),
        }
    }

    /// Runs `action` in a fresh transaction on `branch` and commits it.
    pub fn act<R>(
        &self,
        branch: BranchId,
        action: impl FnOnce(&mut Tx) -> Result<R, Error>,
    ) -> Result<(R, Receipt), Error> {
        let mut tx = self.begin(branch)?;
        let answer = action(&mut tx)?;
        Ok((answer, self.commit(tx).into_result()?))
    }

    /// `principal`'s view of `branch`'s head.
    pub fn view(&self, branch: BranchId, principal: EntityId) -> Result<ReadView, Error> {
        let held = self.hold(Role::PinnedSnapshot)?;
        ReadView::at(
            self.shared.schema.clone(),
            self.root()?,
            Audience::new(principal, branch, self.now()?),
            None,
        )
        .map(|view| view.held(held))
    }

    /// `principal`'s view of an earlier commit of `branch`, disclosed no
    /// further than the head's rights allow. A commit outside `branch`'s
    /// history (head or redo tip) is refused as `UnknownCommit`, exactly as
    /// one that never existed.
    pub fn view_at(
        &self,
        branch: BranchId,
        principal: EntityId,
        commit: worth_id::CommitId,
    ) -> Result<ReadView, Error> {
        let held = self.hold(Role::PinnedSnapshot)?;
        ReadView::at(
            self.shared.schema.clone(),
            self.root()?,
            Audience::new(principal, branch, self.now()?),
            Some(commit),
        )
        .map(|view| view.held(held))
    }

    /// Runs `action` at most once per `key` on `branch`: the idempotency
    /// receipt is a branch row written in the same commit, so a retry —
    /// or a concurrent duplicate — of an applied action changes nothing.
    pub fn act_once<R>(
        &self,
        branch: BranchId,
        key: [u8; 32],
        action: impl FnOnce(&mut Tx) -> Result<R, Error>,
    ) -> Result<Option<(R, Receipt)>, Error> {
        let mut tx = self.begin(branch)?;
        let receipt = receipt_key(key);
        if tx.rows.get(&receipt)?.is_some() {
            return Ok(None);
        }
        tx.rows.put(receipt, crate::rows::cell(Vec::new()))?;
        let answer = action(&mut tx)?;
        Ok(Some((answer, self.commit(tx).into_result()?)))
    }

    /// Registers what schedule action `id` does when it fires.
    pub fn register_action(
        &self,
        id: u64,
        action: impl Fn(&mut Tx, &Occurrence) -> Result<(), Error> + Send + Sync + 'static,
    ) -> Result<(), Error> {
        self.shared
            .actions
            .write()
            .map_err(|_| Error::Poisoned)?
            .insert(id, Arc::new(action));
        Ok(())
    }
}
