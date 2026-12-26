//! The home: the program lowered onto one relational home, whose holder
//! census and close fence are the spine's own, and the handles every other
//! subsystem reaches the spine through.

pub(crate) mod backup;
mod face;
mod fenced;
mod govern;
mod governance;
mod isolated;
mod provider_standing;
pub use isolated::{IsolatedHome, RestoreReport};
mod observed;
mod records;
mod replica;
pub use replica::{ReadReplica, ReplicaConnection, ReplicaSite, ReplicaSource};
mod standing;
mod storage;
mod work;
mod worker;

use std::collections::{BTreeMap, BTreeSet};
use std::marker::PhantomData;
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex};

use worth_authz::BranchOperation;
use worth_home::{Occurrence, OpenReport};
use worth_id::BranchId;
use worth_query_decl::{ActionDecl, ProgramDecl, WorthProgram};
use worth_relational::{HolderCensus, InitialOwner, Reader, Sharing, Tx, MAIN};
use worth_store::{Media, MediaCounterSnapshot, StoreSource};
use worth_value::Timestamp;

pub use backup::{
    audit_publications, inspect_audit, BackupArchive, Coverage, InstalledRelease, TimeSelection,
    VerifiedBase, VerifiedPrefix,
};
pub(crate) use fenced::{discloses_alike, Fenced, Mark};
pub use fenced::{DisclosureFingerprint, InspectionRevision};
pub(crate) use govern::{lost_race, ATTEMPTS};
pub use govern::{GovernanceTx, ProtectedBranch};
pub use governance::{Governance, PrincipalId};
pub use observed::{ObservedValue, ReportConnection, ReportStatus};
pub use provider_standing::{StandingBinding, StandingBindings};
pub(crate) use records::{corrupt, program_space, read_keyed, write_keyed};
pub(crate) use standing::{Occupancy, Standing};
pub use storage::{HomeStorage, MemoRetirement};
pub use work::{HomeTask, HomeTurn, HomeWork, IssuedWork};
pub use worker::{HomeWorker, RunningHomeWorker};

use crate::config::HomeConfig;
use crate::diagnostics::{Diagnostics, TransactionLog};
use crate::lifecycle::FrontDoorOp;
use crate::memo::{FootprintClock, MemoStats, MemoStore};
use crate::produce::ProducerRegistry;
use crate::schema::Lowered;
use crate::Error;

/// Everything one open home shares across its sessions and snapshots.
pub(crate) struct Core {
    pub(crate) rel: worth_home::Home,
    pub(crate) program: ProgramDecl,
    pub(crate) lowered: Arc<Lowered>,
    pub(crate) config: HomeConfig,
    observations: observed::Channels,
    pub(crate) released_rows: AtomicU64,
    pub(crate) replica: Mutex<replica::Routes>,
    pub(crate) transactions: Arc<Mutex<TransactionLog>>,
    /// Where live sessions stand.
    pub(crate) occupied: Occupancy,
    /// The tier-two memo's resident outputs, within the configured budget.
    pub(crate) readings: Arc<Mutex<crate::ReadingStats>>,
    pub(crate) memo: Mutex<MemoStore>,
    /// The footprint versions tier-two memo keys are built from.
    pub(crate) footprints: Mutex<FootprintClock>,
    /// The branches whose schedules are ticking now. A tick never overlaps
    /// another of its own branch, as a publication wake re-entering it
    /// would; independent branches tick at once.
    pub(crate) ticking: Mutex<BTreeSet<BranchId>>,
    pub(crate) worker_schedules: Mutex<std::sync::Weak<ScheduleRegistry>>,
    /// The directories this home publishes standing to as their provider.
    pub(crate) standing_bindings: Mutex<Vec<StandingBinding>>,
}

impl Core {
    /// Admits `op` through its row's fence: once the spine began closing
    /// (the spine's lifecycle is the only close fence), only an operation
    /// whose fence admits a closing home passes.
    pub(crate) fn admit(&self, op: FrontDoorOp) -> Result<(), Error> {
        match self.rel.is_closing() && !op.admitted_while_closing() {
            true => Err(worth_relational::Error::HomeClosed.into()),
            false => Ok(()),
        }
    }

    /// The one write door: admits `op`, then opens a transaction on
    /// `branch`'s head for `actor`'s [`writer`](crate::write::writer),
    /// whose writes the branch's policy admits at commit. What the writer
    /// may see it judges through [`Tx::view`](worth_relational::Tx::view),
    /// on the root the transaction began on.
    pub(crate) fn open_tx(
        &self,
        branch: BranchId,
        actor: Reader,
        op: FrontDoorOp,
    ) -> Result<worth_relational::Tx, Error> {
        self.admit(op)?;
        let mut tx = self.rel.begin(branch, Some(actor.principal()))?;
        tx.set_gate_purpose(actor.purpose());
        Ok(tx)
    }

    /// The home-plane door: admits `op`, then opens a transaction bound to
    /// no principal on [`MAIN`]'s head. It is for the home's own rows only
    /// (governance, spent step-up proofs), which no branch history holds,
    /// so its commit moves no branch a reader sees. Every authenticated
    /// write takes [`Core::open_tx`] instead.
    pub(crate) fn open_home_tx(&self, op: FrontDoorOp) -> Result<worth_relational::Tx, Error> {
        self.admit(op)?;
        Ok(self.rel.begin(MAIN, None)?)
    }

    /// Refuse shared writes and calls into external custody before they start.
    pub(crate) fn require_live(&self, branch: BranchId) -> Result<(), Error> {
        if !self.rel.branch(branch)?.is_live() {
            return Err(worth_relational::Error::EffectPosture { branch }.into());
        }
        Ok(())
    }

    /// Whether `branch` is speculative: memory-only, or a gesture not yet
    /// adopted. What would outlive its rewind never runs on it.
    pub(crate) fn speculative(&self, branch: BranchId) -> Result<bool, Error> {
        Ok(self.rel.branch(branch)?.is_speculative())
    }

    /// Refuses when `branch`'s protection forbids `operation`: a change
    /// the host lands without a merge is a direct write.
    pub(crate) fn permits(
        &self,
        branch: BranchId,
        operation: BranchOperation,
    ) -> Result<(), Error> {
        Ok(self.rel.protection(branch)?.require(operation, branch)?)
    }

    /// Gives a branch created as `name` the protection the program's
    /// branch rules declare for that name.
    fn protect_as(&self, branch: BranchId, name: &str) -> Result<(), Error> {
        let protection = self.program.protection_for(name);
        let sharing = match protection == worth_authz::BranchProtection::open() {
            true => Sharing::Private,
            false => Sharing::Shared(protection),
        };
        if self.rel.branch(branch)?.sharing() != sharing {
            self.rel.set_sharing(branch, sharing, None)?;
        }
        Ok(())
    }

    pub(crate) fn now(&self) -> Result<Timestamp, Error> {
        Ok(self.rel.clock()?)
    }
}

/// A schedule handler, its program erased.
pub(crate) type Handler =
    Arc<dyn Fn(&Arc<Core>, &mut Tx, &Occurrence) -> Result<(), Error> + Send + Sync>;

/// The schedule handlers a home is opened with, by spine action id.
#[derive(Default)]
pub(crate) struct ScheduleRegistry {
    pub(crate) handlers: BTreeMap<u64, (ActionDecl, Handler)>,
}

/// One open home of program `P`. Cheap to clone; every clone shares the
/// same store, root and holders.
pub struct Home<P> {
    pub(crate) core: Arc<Core>,
    pub(crate) schedules: Arc<ScheduleRegistry>,
    program: PhantomData<fn() -> P>,
}

impl<P> Clone for Home<P> {
    fn clone(&self) -> Self {
        Self {
            core: self.core.clone(),
            schedules: self.schedules.clone(),
            program: PhantomData,
        }
    }
}

impl<P> Home<P> {
    fn from_core(core: Arc<Core>, schedules: Arc<ScheduleRegistry>) -> Self {
        Self {
            core,
            schedules,
            program: PhantomData,
        }
    }

    /// Seeds fresh media with this home's published state under a distinct
    /// home id. Reuses the program and rebinds schedule handlers to the new
    /// home. Schedules start paused. Inherited effects cannot dispatch
    /// and new effects start held.
    pub fn environment_fork(
        &self,
        media: impl Media + 'static,
        config: HomeConfig,
    ) -> Result<(Self, OpenReport), Error> {
        self.core.admit(FrontDoorOp::Effects)?;
        config.check(&self.core.program)?;
        if config.transitions != self.core.config.transitions {
            return Err(Error::unsupported(
                "environment_fork",
                "the fork shares the program's transition policy",
            ));
        }
        let (rel, report) = self
            .core
            .rel
            .environment_fork(Arc::new(media), config.relational())?;
        let core = Core::attach(
            rel,
            self.core.program.clone(),
            self.core.lowered.clone(),
            config,
        )?;
        Ok((Self::from_core(core, self.schedules.clone()), report))
    }
}

impl<P: WorthProgram> Home<P> {
    /// Opens the home on `source` with the implementations `bound` gives
    /// its declared producers and host-bound rules.
    pub(crate) fn open_with(
        source: StoreSource,
        config: HomeConfig,
        bound: (&ProducerRegistry, &crate::rules::RuleRegistry),
        schedules: ScheduleRegistry,
        owner: Option<InitialOwner>,
    ) -> Result<(Self, OpenReport), Error> {
        let program = ProgramDecl::of::<P>()?;
        let (core, report) = Core::open(source, program, P::authorization(), config, bound, owner)?;
        Ok((Self::from_core(core, Arc::new(schedules)), report))
    }
}

impl Core {
    fn open(
        source: StoreSource,
        program: ProgramDecl,
        authorization: worth_query_decl::BranchAuthorization,
        config: HomeConfig,
        bound: (&ProducerRegistry, &crate::rules::RuleRegistry),
        owner: Option<InitialOwner>,
    ) -> Result<(Arc<Self>, OpenReport), Error> {
        let lowered = backup::lower(&program, &authorization, &config, bound)?;
        let (rel, report) = worth_home::Home::open_from(
            source,
            lowered.schema.clone(),
            config
                .relational()
                .archive_program(program.name(), program.version()),
            owner,
        )?;
        Ok((
            Self::attach(rel, program, Arc::new(lowered), config)?,
            report,
        ))
    }

    pub(crate) fn attach(
        rel: worth_home::Home,
        program: ProgramDecl,
        lowered: Arc<Lowered>,
        config: HomeConfig,
    ) -> Result<Arc<Self>, Error> {
        let core = Self {
            replica: Mutex::default(),
            released_rows: AtomicU64::default(),
            observations: observed::Channels::new(program.parts().observed),
            readings: Arc::default(),
            memo: Mutex::new(MemoStore::new(config.memo_budget)),
            footprints: Mutex::new(FootprintClock::default()),
            ticking: Mutex::default(),
            worker_schedules: Mutex::default(),
            standing_bindings: Mutex::default(),
            rel,
            program,
            lowered,
            config,
            transactions: Arc::new(Mutex::new(TransactionLog::new())),
            occupied: Occupancy::default(),
        };
        // The main branch is born with the protection the program's rules
        // declare for "main"; an administrator's later change stands.
        let main = core.rel.branch(MAIN)?;
        if main.is_live() && main.sharing() == Sharing::Private {
            core.protect_as(MAIN, "main")?;
        }
        Ok(Arc::new(core))
    }
}

impl<P> Home<P> {
    /// The home's clock now: the instant grant windows, live cutoffs and
    /// commit records are decided against.
    pub fn clock(&self) -> Result<Timestamp, Error> {
        self.core.now()
    }

    /// The id this home was opened under. A fork or restored child has another.
    pub fn home_id(&self) -> worth_id::HomeId {
        self.core.rel.home_id()
    }

    /// The recovery epoch this open stamps under. Every reopen begins a later one.
    pub fn recovery_epoch(&self) -> worth_id::RecoveryEpoch {
        self.core.rel.epoch()
    }

    /// The checked program this home runs.
    pub fn program(&self) -> &ProgramDecl {
        &self.core.program
    }

    /// The home's diagnostic feeds.
    pub fn diagnostics(&self) -> Diagnostics {
        Diagnostics::new(
            self.core.readings.clone(),
            self.core.rel.dispatch_meter(),
            self.core.transactions.clone(),
            self.core.lowered.clone(),
        )
    }

    /// The home's storage: page cache, budget, blob reclamation and scrub.
    pub fn storage(&self) -> HomeStorage<'_> {
        HomeStorage::new(&self.core)
    }

    /// The home-wide governance plane: principals, groups, grants and
    /// branch protection. None of it rewinds with a branch.
    pub fn governance(&self) -> Governance<'_> {
        Governance::new(&self.core)
    }

    /// What the tier-two memo holds and has reused since the home opened.
    pub fn memo_stats(&self) -> Result<MemoStats, Error> {
        let restarts = self.core.footprints.lock()?.restarts();
        Ok(self.core.memo.lock()?.stats(restarts))
    }

    /// Stop selected producer measurements and discard their counters.
    /// The resident memo and its lifetime totals are unchanged.
    pub fn reset_producer_stats(&self) -> Result<(), Error> {
        self.core.memo.lock()?.samples.clear();
        self.core.lowered.schema.reset_settlement_stats();
        Ok(())
    }

    /// The live holders of this home, by role.
    pub fn census(&self) -> Result<HolderCensus, Error> {
        Ok(self.core.rel.census()?)
    }

    /// Closes the home: the first call raises the spine's admission fence,
    /// so no session, snapshot, gesture, upload or commit is admitted from
    /// then on; it refuses with the census while any holder is live (never
    /// abandoning one), and once none is, discards every memory-only branch
    /// whose protection does not forbid deleting it, with its name and any
    /// history line or bookmark it is, then seals, checkpoints and closes
    /// the home.
    pub fn close(&self) -> Result<(), Error> {
        Ok(self.core.rel.close()?)
    }

    /// Writes a checkpoint, so a reopen replays only what follows it.
    pub fn checkpoint(&self) -> Result<u64, Error> {
        Ok(self.core.rel.checkpoint()?)
    }

    /// Durably advances the on-disk `durable_tail` floor to the synced WAL tip.
    /// Call before opening an external read-only snapshot when configured with
    /// [`crate::TailFence::WalDurable`].
    pub fn fence_tail(&self) -> Result<u64, Error> {
        Ok(self.core.rel.fence_tail()?)
    }

    /// The media's operation counters since the home opened: syncs,
    /// writes and reads.
    pub fn media_counters(&self) -> MediaCounterSnapshot {
        self.core.rel.media_counters()
    }
}
