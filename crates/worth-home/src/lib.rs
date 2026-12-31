//! One store, one published root and one writer per branch. Every mutation uses
//! [`publish`] and the same typed delta that recovery applies.

//! ```
//! use std::sync::Arc;
//! use worth_authz::FieldPolicy;
//! use worth_id::{HomeId, SchemaAspectId, ScopeKey, TableId};
//! use worth_home::{Home, HomeConfig};
//! use worth_relational::{AspectDecl, Schema, MAIN};
//! use worth_store::{RamDisk, RamMedia};
//! use worth_value::{ManualClock, Timestamp, Value};
//! let (item, weight) = (TableId::new(1), SchemaAspectId::new(1));
//! let schema = Schema::builder().table(item).aspect(AspectDecl::fields(weight, item, &[FieldPolicy::Open])).build()?;
//! let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(0)));
//! let config = HomeConfig::new(HomeId::from_bytes([1; 16]), clock);
//! let (home, _) = Home::open(RamMedia::new(&RamDisk::new()), schema, config)?;
//! let (parcel, receipt) = home.act(MAIN, |tx| {
//!     let parcel = tx.create(item, 0, ScopeKey::named("private"))?;
//!     tx.put(parcel, weight, vec![Value::Int(7)])?;
//!     Ok(parcel)
//! })?;
//! assert!(receipt.changed());
//! assert_eq!(home.begin(MAIN, None)?.get(parcel, weight)?, Some(vec![Value::Int(7)]));
//! # Ok::<(), worth_relational::Error>(())
//! ```

#![forbid(unsafe_code)]

mod approval;
mod archive;
mod audit;
mod branch_action;
mod proposal;
mod signed;
pub use audit::{
    audit_publications, AuditEffect, AuditEvent, AuditPublication, AuditWrite, RecordedAccount,
};
pub use signed::SignedPlan;
mod authority_rows;
pub use archive::{authority_marks, inspect_prefix, PrefixReport, RetainedEffects};
mod backup;
mod blind;
mod blob_gc;
pub use blob_gc::BlobReclamation;
mod break_glass;
mod checkpoint;
mod clock;
mod close;
mod commit_preview;
mod config;
mod declarations;
mod deleted;
mod divergence;
mod due;
mod effects;
mod inventory;
mod ledger;
pub use ledger::EffectPin;
mod gate_disclosure;
mod git;
mod memo;
pub use memo::{MemoBudget, ReadingStats};
mod home_records;
mod initial_sharing;
mod keeping;
mod kernel;
mod keyed;
mod lanes;
mod later_revocations;
mod leases;
mod live;
mod merge_gate;
mod merge_inputs;
mod merge_policy;
mod merge_preview;
mod merge_rehearsal;
mod merge_review;
mod merge_touches;
mod merging;
mod noted;
mod occurrence;
mod open;
mod operation;
mod posture;
mod probe_resumption;
pub use probe_resumption::ProbeResumption;
mod publish;
mod readiness;
mod reconcile;
mod record_edit;
mod refs;
mod release;
mod replay;
mod replica;
mod resettle;
mod restore;
mod retention;
mod step_up;
pub use replica::{Replica, ReplicaGrant, ReplicaStatus};
mod rewind;
mod schedules;
mod session;
mod shown;
mod transactions;
pub use transactions::{TransactionEvent, TransactionKind};
mod source_read;
mod tags;
mod transition;
mod uploads;
mod visible;
mod work_lanes;
use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    sync::{Arc, Condvar, Mutex, MutexGuard, RwLock},
};
use worth_id::BranchId;
use worth_store::Store;
use worth_value::Timestamp;

pub use worth_relational::Error;
use worth_relational::{
    admit, Admission, BranchHead, BranchRef, DbRoot, LogPosition, PinSnapshotOp, ReadView, Reader,
    Role, Schema, Staged, Tx,
};

pub use backup::{inspect_checkpoint, CheckpointReport};
pub use break_glass::{
    BreakGlassAudit, BreakGlassReason, BreakGlassRequest, Elevation, MAX_BREAK_GLASS_REASON,
    MAX_BREAK_GLASS_TTL,
};
pub use close::SessionHold;
pub use commit_preview::CommitPreview;
pub use config::{DeliveryPolicy, HomeConfig, MaintenancePolicy, SchedulePolicy};
pub use divergence::Divergence;
pub use due::WorkDue;
pub use home_records::{
    keyed_record_write, HomeRecord, HomeRecords, RecordKey, RecordPage, RedoFutures,
};
pub use inventory::{recovery_lineage, recovery_release};
pub use keyed::{KeyedOutcome, KeyedRun, Landed, SignedClaim, SignedLookup};
pub use later_revocations::LaterRevocations;
pub use live::{CommitNotice, DispatchMeter, EntryWatch, LiveDispatch, Polled, Subscription};
pub use merge_inputs::MergeOptions;
pub use merge_preview::MergeLanding;
pub use merging::MergePreview;
pub use noted::{DeleteNote, ForkNote, ForkPlan, ForkProtection};
pub use occurrence::{tick_of, timestamp_of, try_tick_of, Occurrence};
pub use open::OpenReport;
pub use proposal::{ApprovalProposal, BranchIntent, ExtraClauses, PublicationWrite};
pub use publish::{CommitOutcome, Receipt};
pub use publish::{Dispatch, Probe, ProviderAttempt};
pub use publish::{DriveReport, EffectDriver, ProviderFence};
pub use readiness::ApprovalReadiness;
pub use reconcile::{Reconciled, ReconciliationStatus};
pub use record_edit::{Bookmark, HistoryLine};
pub use refs::RefTransaction;
pub use release::ReleaseFence;
pub use replay::{CommitNote, ReplayActor, ReplayAs, RevertPlan};
pub use restore::{LaterAuthority, Restored};
pub use retention::LineRetirement;
pub use schedules::{Fired, Firing, ScheduleTick};
pub use shown::PostureChange;
pub use uploads::BlobUpload;
pub use work_lanes::WorkLaneMask;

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
    /// While a checkpoint flushes off every lane: the deltas spliced since
    /// its snapshot, spliced again onto the cold root it opens.
    pub(crate) since_checkpoint: Option<Vec<(Arc<Staged>, LogPosition)>>,
    /// A clean open's incarnation, not yet logged: the first cut that logs
    /// a record logs it first.
    pub(crate) opening: Option<open::Opening>,
}

pub(crate) struct Shared {
    pub(crate) schema: Schema,
    declarations: declarations::Declarations,
    pub(crate) store: Store,
    birth_key: Option<worth_store::BirthKey>,
    snapshot_authority: Option<Box<Mutex<Option<Home>>>>,
    /// The incarnation this process runs as, logged or deferred: claims of
    /// every earlier one are abandoned.
    incarnation: u64,
    pub(crate) config: HomeConfig,
    pub(crate) writer: Mutex<Writer>,
    group: publish::group::Queue,
    /// Woken whenever the root readers see advances, or the writer is poisoned.
    pub(crate) shown: Condvar,
    /// The root readers see.
    pub(crate) published: RwLock<Arc<DbRoot>>,
    access: Arc<worth_relational::AccessCache>,
    /// Each live branch's writer lane.
    pub(crate) lanes: lanes::Lanes,
    /// One checkpoint (or environment seed) flushes at a time.
    pub(crate) checkpointing: Mutex<()>,
    /// Set while blob collection has nothing left to do.
    pub(crate) reclaimed: Mutex<Option<blob_gc::Settled>>,
    pub(crate) reconciliation: worth_signal::SharedWindow<Reconciled>,
    pub(crate) posture: worth_signal::SharedWindow<PostureChange>,
    pub(crate) transactions: worth_signal::SharedWindow<TransactionEvent>,
    pub(crate) revisions: worth_signal::SharedWindow<work_lanes::WorkLaneMask>,
    /// Transactions begun, the nonce of the next.
    pub(crate) begun: AtomicU64,
    families: std::sync::OnceLock<Arc<worth_relational::FamilyCustody>>,
    pub(crate) actions: RwLock<BTreeMap<u64, Action>>,
    pub(crate) readings: Arc<Mutex<worth_relational::Readings>>,
    pub(crate) live: Mutex<live::Live>,
    clock: clock::AuthorityClock,
    poisoned: AtomicBool,
    /// Keyed runs executing now, or staged and not yet published.
    pub(crate) keyed: keyed::InFlight,
    /// The close fence and the counts of sessions and snapshots.
    pub(crate) admission: Arc<Admission>,
    pins: Arc<worth_relational::SnapshotPins>,
}

/// One open home. Cheap to clone; every clone shares the same store and root.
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
    /// Tree nodes this home has loaded from its store's pages since it opened. A root a
    /// checkpoint left cold loads each node a read reaches; a resident root loads none.
    pub fn tree_loads(&self) -> Result<u64, Error> {
        Ok(self.root()?.pages.loads())
    }
    /// Physical leaf entries decoded across the home's paged trees.
    /// Hits in the decoded page cache add no rows.
    pub fn decoded_rows(&self) -> Result<u64, Error> {
        Ok(self.root()?.pages.decoded_rows())
    }
    /// The home lane, refused once a lost WAL append poisoned it: no publish, checkpoint or fork
    /// may build on a root the WAL may not hold. Maintenance (a checkpoint's snapshot and swap,
    /// a close's census) takes it here; a publication enters through
    /// [`enter_writer`](Self::enter_writer), past the close fence.
    pub(crate) fn writer(&self) -> Result<MutexGuard<'_, Writer>, Error> {
        let writer = self.shared.writer.lock().map_err(|_| Error::Poisoned)?;
        if self.shared.poisoned.load(Ordering::Acquire) {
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
    /// Monotonic authority time. WAL records and checkpoints persist the latch so
    /// rollback cannot revive expired rights. Read-only advances can be lost on crash.
    pub(crate) fn now(&self) -> Result<Timestamp, Error> {
        Ok(self.shared.clock.sample()?.timestamp())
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
    pub fn blobs(&self) -> &worth_store::BlobStore {
        self.store().blobs()
    }
    pub fn cache_pool(&self) -> &worth_store::SharedCachePool {
        self.store().pages().cache_pool()
    }
    /// Borrow archive enrollment without granting WAL or checkpoint access.
    pub fn archive_control(&self) -> worth_store::ArchiveControl<'_> {
        self.store().archive_control()
    }
    pub fn branch(&self, branch: BranchId) -> Result<BranchRef, Error> {
        Ok(*self.root()?.reference(branch)?)
    }
    /// The token expecting `branch`'s current head in this home, for [`Home::commit`].
    pub fn branch_head(&self, branch: BranchId) -> Result<BranchHead, Error> {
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
    /// `reader`'s view of `branch`'s head, or with `at` of an earlier commit of `branch`,
    /// disclosed no further than the head's rights allow. A commit outside `branch`'s history
    /// (head or redo tip) is refused as `UnknownCommit`, exactly as one that never existed.
    pub fn view(
        &self,
        branch: BranchId,
        reader: impl Into<Reader>,
        at: Option<worth_id::CommitId>,
    ) -> Result<ReadView, Error> {
        let view = self.pin_view(branch, reader.into(), at)?;
        self.admit_snapshot_view(&view)?;
        Ok(view)
    }

    // Private until the caller checks release. A directory listing judges
    // the named branches together and discloses nothing about main.
    fn pin_view(
        &self,
        branch: BranchId,
        reader: Reader,
        at: Option<worth_id::CommitId>,
    ) -> Result<ReadView, Error> {
        let pass = admit::<PinSnapshotOp>(&self.shared.admission)?;
        let held = self.hold(&pass, Role::PinnedSnapshot)?;
        let audience = reader.on(branch, self.now()?);
        // Register the snapshot before a ref move can retire its root.
        let root = self.shared.published.read().map_err(|_| Error::Poisoned)?;
        self.check_health()?;
        let view = ReadView::at(self.shared.schema.clone(), root.clone(), audience, at)
            .and_then(|view| view.held(held, &self.shared.pins, self.shared.access.clone()))?;
        Ok(view)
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
    /// What schedule action `id` was registered to do.
    fn registered(&self, id: u64) -> Result<Action, Error> {
        let actions = self.shared.actions.read().map_err(|_| Error::Poisoned)?;
        actions.get(&id).cloned().ok_or(Error::UnknownAction(id))
    }
}
impl Home {
    /// The incarnation this process runs as. A deferred open has not
    /// logged it yet, but the previous process's claims are dead already.
    pub(crate) fn incarnation(&self) -> u64 {
        self.shared.incarnation
    }
    /// Keep checkpoint pages and blobs stable while other writers continue.
    fn checkpoint_guard(&self) -> Result<MutexGuard<'_, ()>, Error> {
        self.shared
            .checkpointing
            .lock()
            .map_err(|_| Error::Poisoned)
    }
}
