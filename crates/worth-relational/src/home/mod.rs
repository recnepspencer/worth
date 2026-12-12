//! The home: one store, one published root, one writer per branch. Every
//! mutation — commits, branch movements, effect transitions, schedule
//! frontiers — is a typed root delta that goes through [`publish`], the
//! same apply recovery replays. Each branch's deltas are decided under its
//! own lane ([`lanes`]); the home lane is held only to splice a staged
//! delta onto the newest root and append it to the WAL.

mod action_plan;
mod approval;
mod archive;
mod audit;
pub use audit::{audit_publications, AuditEvent, AuditPublication, AuditWrite, RecordedAccount};
mod authority_rows;
pub use archive::{authority_marks, inspect_prefix, PrefixReport, RetainedEffects};
mod backup;
mod blind;
mod blob_gc;
mod break_glass;
mod checkpoint;
mod close;
mod config;
mod declarations;
mod deleted;
mod divergence;
mod driving;
mod due;
mod effects;
mod git;
mod group;
mod home_records;
mod keyed;
mod lanes;
mod leases;
mod live;
mod merge_gate;
mod merge_inputs;
mod merge_policy;
mod merge_preview;
mod merge_review;
mod merging;
mod noted;
mod open;
mod operation;
mod posture;
mod publish;
mod readiness;
mod receipt;
mod reconcile;
mod record_edit;
mod replay;
mod replica;
mod restore;
pub use replica::{Replica, ReplicaGrant, ReplicaStatus};
mod rewind;
mod schedules;
mod session;
mod shown;
mod tags;
mod transition;
mod uploads;
mod visible;
mod volatile;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, RwLock};

use worth_id::BranchId;
use worth_store::Store;
use worth_value::Timestamp;

use crate::commit::{DbRoot, LogPosition, Staged, Tx};
use crate::git::{BranchRef, ExpectedHeadToken};
use crate::lifecycle::{admit, Admission, PinSnapshotOp, Role};
use crate::rows::RowSpace;
use crate::schema::Schema;
use crate::time::Occurrence;
use crate::view::{ReadView, Reader};
use crate::Error;

pub use action_plan::{ActionPlan, ActionReadiness, ApprovalOutcome, ReadinessReason};
pub use backup::{inspect_checkpoint, recovery_lineage, recovery_release, CheckpointReport};
pub use break_glass::{
    BreakGlassAudit, BreakGlassReason, BreakGlassRequest, Elevation, MAX_BREAK_GLASS_REASON,
    MAX_BREAK_GLASS_TTL,
};
pub use close::SessionHold;
pub use config::HomeConfig;
pub use divergence::Divergence;
pub use driving::{DriveReport, EffectDriver, ProviderFence};
pub use home_records::HomeRecords;
pub use keyed::{KeyedOutcome, KeyedRun};
pub use live::{EntryWatch, LiveChange, Polled, Subscription};
pub use merge_preview::MergeLanding;
pub use merging::{MergeOptions, MergePreview};
pub use noted::{DeleteNote, ForkNote, ForkPlan, ForkProtection};
pub use open::OpenReport;
pub use posture::{PostureChange, PostureWatch};
pub use publish::{Dispatch, Probe, ProviderAttempt};
pub use readiness::{ApprovalProgress, GateReadiness, MergeReadiness};
pub use receipt::{CommitOutcome, Receipt};
pub use reconcile::{ReconciliationStatus, ReconciliationWatch};
pub use record_edit::{Bookmark, HistoryLine, RecordChange};
pub use replay::{CommitNote, ReplayAs};
pub use schedules::Fired;
pub use uploads::BlobUpload;

/// An action a schedule runs when it fires.
type Action = Arc<dyn Fn(&mut Tx, &Occurrence) -> Result<(), Error> + Send + Sync>;

/// The home lane: held only to splice a staged delta onto the newest root
/// and append its record, and for the census of a close.
pub(crate) struct Writer {
    /// The newest root: every delta the WAL holds.
    pub(crate) root: Arc<DbRoot>,
    /// Bumped by every delta that writes home rows or changes the set of
    /// branches; a delta decided under an older value is decided again.
    pub(crate) home_version: u64,
    /// Appended deltas readers cannot see yet.
    pub(crate) shown: shown::Shown,
    pub(crate) poisoned: bool,
    /// While a checkpoint flushes off every lane: the deltas spliced since
    /// its snapshot, spliced again onto the cold root it opens.
    pub(crate) since_checkpoint: Option<Vec<(Arc<Staged>, LogPosition)>>,
}

pub(crate) struct Shared {
    pub(crate) schema: Schema,
    declarations: declarations::Declarations,
    pub(crate) store: Store,
    pub(crate) config: HomeConfig,
    pub(crate) writer: Mutex<Writer>,
    group: group::Queue,
    /// Woken whenever the root readers see advances, or the writer is
    /// poisoned.
    pub(crate) shown: Condvar,
    /// The root readers see.
    pub(crate) published: RwLock<Arc<DbRoot>>,
    access: Arc<crate::view::AccessCache>,
    /// Each live branch's writer lane.
    pub(crate) lanes: lanes::Lanes,
    /// One checkpoint (or environment seed) flushes at a time.
    pub(crate) checkpointing: Mutex<()>,
    /// Watchers of the fleet's reconciliation.
    pub(crate) reconciliation: reconcile::Watchers,
    /// Watchers of the home's authority postures.
    pub(crate) posture: posture::Watchers,
    /// Transactions begun, the nonce of the next.
    pub(crate) begun: AtomicU64,
    pub(crate) actions: RwLock<BTreeMap<u64, Action>>,
    pub(crate) live: Mutex<live::Live>,
    /// The latest authority-clock reading handed out, in unix micros.
    pub(crate) latest: AtomicI64,
    /// Observed channels and their sequence; never logged.
    pub(crate) volatile: RwLock<(RowSpace, u64)>,
    /// Keyed runs executing now.
    pub(crate) keyed: keyed::InFlight,
    /// The close fence and the counts of sessions and snapshots.
    pub(crate) admission: Arc<Admission>,
    pins: Arc<crate::commit::SnapshotPins>,
}

/// One open home. Cheap to clone; every clone shares the same store and
/// root.
#[derive(Clone)]
pub struct Home {
    pub(crate) shared: Arc<Shared>,
}

impl Home {
    /// Tree nodes this home has persisted to its store's pages since it
    /// opened. A checkpoint persists only the nodes it built since the
    /// last: whatever is still on the pages it last wrote is linked again.
    pub fn tree_persists(&self) -> Result<u64, Error> {
        Ok(self.root()?.pages.persists())
    }

    /// Tree nodes this home has loaded from its store's pages since it
    /// opened. A root a checkpoint left cold loads each node a read
    /// reaches; a resident root loads none.
    pub fn tree_loads(&self) -> Result<u64, Error> {
        Ok(self.root()?.pages.loads())
    }

    /// The home lane, refused once a lost WAL append poisoned it: no
    /// publish, checkpoint or fork may build on a root the WAL may not hold.
    /// Maintenance (a checkpoint's snapshot and swap, a close's census)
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
            .clone())
    }

    /// The authority clock: the wall clock, latched so it never steps back.
    /// Every WAL record and every checkpoint (a close's included) carries
    /// the latch, and a reopen resumes from the latest it replays, so a
    /// grant or emergency elevation seen expired at or before the last
    /// durable write stays expired however the wall clock is set back,
    /// across crashes and restarts too. Reads write nothing: a reading
    /// taken after the last durable write is lost with a crash.
    pub(crate) fn now(&self) -> Result<Timestamp, Error> {
        let wall = self.shared.config.clock.wall()?.unix_micros();
        let latched = self.shared.latest.fetch_max(wall, Ordering::SeqCst);
        Ok(Timestamp::from_unix_micros(latched.max(wall)))
    }

    /// The home's clock now: the instant grant validity windows, live
    /// delivery cutoffs and schedules are decided against.
    pub fn clock(&self) -> Result<Timestamp, Error> {
        self.now()
    }

    pub fn schema(&self) -> &Schema {
        &self.shared.schema
    }

    fn store(&self) -> &Store {
        &self.shared.store
    }

    pub fn home_id(&self) -> worth_id::HomeId {
        self.store().home()
    }

    pub fn epoch(&self) -> worth_id::RecoveryEpoch {
        self.store().epoch()
    }

    pub fn media_counters(&self) -> worth_store::MediaCounterSnapshot {
        self.store().media_counters()
    }

    /// Assigned tail for diagnostics only. This is not a publication fence.
    pub fn last_lsn(&self) -> worth_store::Lsn {
        self.store().last_lsn()
    }

    /// Pin an existing WAL interval for read-only inspection.
    pub fn read_durable_range(
        &self,
        after: u64,
        through: u64,
    ) -> Result<worth_store::DurableRange<'_>, worth_store::Error> {
        self.store().read_durable_range(after, through)
    }

    pub fn blobs(&self) -> &worth_store::BlobStore {
        self.store().blobs()
    }

    pub fn cache_pool(&self) -> &worth_store::SharedCachePool {
        self.store().pages().cache_pool()
    }

    pub fn activate_archive(
        &self,
        receipt: &worth_store::BackupReceipt,
    ) -> Result<worth_store::ArchiveStatus, worth_store::Error> {
        self.store().activate_archive(receipt)
    }

    pub fn archive_status(&self) -> Result<Option<worth_store::ArchiveStatus>, worth_store::Error> {
        self.store().archive_status()
    }

    pub fn branch(&self, branch: BranchId) -> Result<BranchRef, Error> {
        Ok(*self.root()?.reference(branch)?)
    }

    /// The token expecting `branch`'s current head in this home, for
    /// [`Home::commit`].
    pub fn expected_head(&self, branch: BranchId) -> Result<ExpectedHeadToken, Error> {
        let root = self.root()?;
        Ok(root.reference(branch)?.token(root.home))
    }

    pub fn branches(&self) -> Result<Vec<BranchRef>, Error> {
        Ok(self.root()?.branches.values().copied().collect())
    }

    /// Physical subject resolutions by the shared read cache. Operator
    /// diagnostics only, never disclosed to a reader.
    pub fn access_resolutions(&self) -> u64 {
        self.shared.access.resolutions()
    }

    /// `reader`'s view of `branch`'s head, or with `at` of an earlier
    /// commit of `branch`, disclosed no further than the head's rights
    /// allow. A commit outside `branch`'s history (head or redo tip) is
    /// refused as `UnknownCommit`, exactly as one that never existed.
    pub fn view(
        &self,
        branch: BranchId,
        reader: impl Into<Reader>,
        at: Option<worth_id::CommitId>,
    ) -> Result<ReadView, Error> {
        let pass = admit::<PinSnapshotOp>(&self.shared.admission)?;
        let held = self.hold(&pass, Role::PinnedSnapshot)?;
        let audience = reader.into().on(branch, self.now()?);
        // Register the snapshot before a ref move can retire its root.
        let root = self.shared.published.read().map_err(|_| Error::Poisoned)?;
        ReadView::at(self.shared.schema.clone(), root.clone(), audience, at)
            .and_then(|view| view.held(held, &self.shared.pins, self.shared.access.clone()))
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

impl Home {
    /// Keep checkpoint pages and blobs stable while other writers continue.
    pub(super) fn checkpoint_guard(&self) -> Result<MutexGuard<'_, ()>, Error> {
        self.shared
            .checkpointing
            .lock()
            .map_err(|_| Error::Poisoned)
    }
}
