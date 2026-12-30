//! One lowered program and relational home. The spine owns holder counts
//! and the close fence shared by all handles.

mod answers;
pub(crate) mod backup;
pub(crate) use answers::{read_part, AnswerChecks, BoundPart};
pub use answers::{AnswerRejection, UploadedParts};
mod cases;
pub(crate) use cases::{CaseProducer, Installed};
mod enumeration;
mod face;
mod fenced;
mod govern;
mod governance;
mod isolated;
mod pinned;
pub(crate) use pinned::{again, Pinned};
mod provider_standing;
pub use isolated::{IsolatedHome, RestoreReport};
mod observed;
mod recipe;
pub(crate) use recipe::{
    ends_request, head_decides, passing, Asks, Call, Evidence, Question, Recipe, Recipes,
};
mod records;
mod replica;
/// Missing row, absent field, withheld field, or disclosed value.
pub(crate) type ReplicaRow = Option<Vec<Option<Option<crate::Value>>>>;
pub use replica::{ReadReplica, ReplicaConnection, ReplicaSite, ReplicaSource};
mod standing;
mod storage;
mod work;
mod worker;

use std::collections::{BTreeMap, BTreeSet};
use std::marker::PhantomData;
use std::sync::{atomic::AtomicU64, Arc, Mutex};

use worth_authz::BranchOperation;
use worth_home::{Occurrence, OpenReport};
use worth_id::BranchId;
use worth_query_decl::{ActionDecl, ProgramDecl, WorthProgram};
use worth_relational::{HolderCensus, InitialOwner, Reader, Tx, MAIN};
use worth_store::{Media, MediaCounterSnapshot, StoreSource};
use worth_value::Timestamp;

pub use backup::{
    audit_publications, inspect_audit, BackupArchive, Coverage, InstalledRelease, TimeSelection,
    VerifiedBase, VerifiedPrefix,
};
pub(crate) use fenced::{discloses_alike, Fenced, Mark};
pub use fenced::{DisclosureFingerprint, InspectionRevision};

pub use govern::{GovernanceTx, ProtectedBranch};
pub use governance::{Governance, PrincipalId};
pub use observed::{ObservedValue, ReportConnection, ReportStatus};
pub use provider_standing::{StandingBinding, StandingBindings};
pub(crate) use records::{
    corrupt, governance_record_write, program_space, read_keyed, record_of, scan_keyed,
    scan_keyed_filtered, write_expiring_keyed, write_keyed,
};
pub(crate) use standing::{Occupancy, Standing};
pub use storage::{ExpiredRecordRetirement, HomeStorage, MemoRetirement};
pub use work::{HomeTask, HomeTurn, HomeWork, IssuedWork};
pub use worker::{HomeWorker, RunningHomeWorker};

use crate::config::HomeConfig;
use crate::memo::{MemoStats, MemoStore};
use crate::produce::ProducerRegistry;
use crate::schema::Lowered;
use crate::Error;

/// Everything one open home shares across its sessions and snapshots.
pub(crate) struct Core {
    pub(crate) rel: worth_home::Home,
    pub(crate) installed: Installed,
    pub(crate) program: ProgramDecl,
    pub(crate) lowered: Arc<Lowered>,
    pub(crate) config: HomeConfig,
    observations: observed::Channels,
    pub(crate) released_rows: AtomicU64,
    pub(crate) replica: Mutex<replica::Routes>,
    /// Where live sessions stand.
    pub(crate) occupied: Occupancy,
    /// The tier-two memo's resident outputs, within the configured budget.
    pub(crate) readings: Arc<Mutex<crate::ReadingStats>>,
    pub(crate) memo: Arc<Mutex<MemoStore>>,
    /// The branches whose schedules are ticking now. A tick never overlaps
    /// another of its own branch, as a publication wake re-entering it
    /// would; independent branches tick at once.
    pub(crate) ticking: Mutex<BTreeSet<BranchId>>,
    pub(crate) worker_schedules: Mutex<std::sync::Weak<ScheduleRegistry>>,
    /// The directories this home publishes standing to as their provider.
    pub(crate) standing_bindings: Mutex<Vec<StandingBinding>>,
}

impl Core {
    /// Refuse new work before callbacks. Each publication rechecks its own fence.
    pub(crate) fn require_open(&self) -> Result<(), Error> {
        match worth_relational::Fence::HolderEntry.admits(self.rel.lifecycle()) {
            false => Err(worth_relational::Error::HomeClosed.into()),
            true => Ok(()),
        }
    }

    /// The one write door: opens a transaction on
    /// `branch`'s head for `actor`, whose writes the branch's policy admits
    /// at commit for no purpose. What the writer may see, for the purpose it
    /// acts for, it judges through [`Tx::view`](worth_relational::Tx::view),
    /// on the root the transaction began on.
    pub(crate) fn open_tx(
        &self,
        branch: BranchId,
        actor: Reader,
    ) -> Result<worth_relational::Tx, Error> {
        self.require_open()?;
        Ok(self.rel.begin(branch, Some(actor))?)
    }

    /// The home-plane door: opens a transaction bound to
    /// no principal on [`MAIN`]'s head. It is for the home's own rows only
    /// (governance, spent step-up proofs), which no branch history holds,
    /// so its commit moves no branch a reader sees. Every authenticated
    /// write takes [`Core::open_tx`] instead.
    pub(crate) fn open_home_tx(&self) -> Result<worth_relational::Tx, Error> {
        self.require_open()?;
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
    pub(crate) twice: Option<&'static str>,
}

/// One open home of program `P`. Cheap to clone; every clone shares the
/// same store, root and holders.
pub struct Home<P> {
    pub(crate) core: Arc<Core>,
    pub(crate) schedules: Arc<ScheduleRegistry>,
    // Scope proofs apply to the exact type, even for a hand-written generic scope.
    program: PhantomData<fn(P) -> P>,
}

impl<P> Clone for Home<P> {
    #[inline]
    fn clone(&self) -> Self {
        Self {
            core: self.core.clone(),
            schedules: self.schedules.clone(),
            program: PhantomData,
        }
    }
}

impl<P> Home<P> {
    #[inline]
    fn from_core(core: Arc<Core>, schedules: Arc<ScheduleRegistry>) -> Self {
        Self {
            core,
            schedules,
            program: PhantomData,
        }
    }

    /// Use the same open home through a declared part.
    #[inline]
    pub fn part<M: worth_query_decl::WorthPart>(&self) -> Home<M>
    where
        P: worth_query_decl::Contains<M>,
    {
        Home::from_core(self.core.clone(), self.schedules.clone())
    }

    /// Seeds fresh media with this home's published state under a distinct
    /// home id. Reuses the program and rebinds schedule handlers to the new
    /// home. Schedules start paused. Inherited effects cannot dispatch
    /// and new effects start held.
    #[inline]
    pub fn environment_fork(
        &self,
        media: impl Media + 'static,
        config: HomeConfig,
    ) -> Result<(Self, OpenReport), Error>
    where
        P: WorthProgram,
    {
        let (core, report) = self.core.environment_fork(Arc::new(media), config)?;
        Ok((Self::from_core(core, self.schedules.clone()), report))
    }
}

impl<P: WorthProgram> Home<P> {
    /// Opens the home on `source` with the implementations `bound` gives
    /// its declared producers and host-bound rules.
    #[inline]
    pub(crate) fn open_with(
        source: StoreSource,
        config: HomeConfig,
        bound: (&ProducerRegistry, &crate::rules::RuleRegistry),
        (schedules, mut installed): (ScheduleRegistry, Installed),
        owner: Option<InitialOwner>,
    ) -> Result<(Self, OpenReport), Error> {
        let program = ProgramDecl::of::<P>()?;
        installed.admit(&program)?;
        let (core, report) = Core::open(
            source,
            program,
            P::authorization(),
            config,
            (bound, installed),
            owner,
        )?;
        Ok((Self::from_core(core, Arc::new(schedules)), report))
    }
}

impl Core {
    fn environment_fork(
        &self,
        media: Arc<dyn Media>,
        config: HomeConfig,
    ) -> Result<(Arc<Self>, OpenReport), Error> {
        self.require_open()?;
        config.check(&self.program)?;
        if config.transitions != self.config.transitions {
            return Err(Error::unsupported(
                "environment_fork",
                "the fork shares the program's transition policy",
            ));
        }
        let (rel, report) = self.rel.environment_fork(media, config.relational())?;
        let core = Core::attach(
            rel,
            self.program.clone(),
            self.lowered.clone(),
            config,
            self.installed.clone(),
        )?;
        Ok((core, report))
    }
    fn open(
        source: StoreSource,
        program: ProgramDecl,
        authorization: worth_query_decl::BranchAuthorization,
        config: HomeConfig,
        (bound, installed): ((&ProducerRegistry, &crate::rules::RuleRegistry), Installed),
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
            Self::attach(rel, program, Arc::new(lowered), config, installed)?,
            report,
        ))
    }

    pub(crate) fn attach(
        rel: worth_home::Home,
        program: ProgramDecl,
        lowered: Arc<Lowered>,
        config: HomeConfig,
        installed: Installed,
    ) -> Result<Arc<Self>, Error> {
        let readings = Arc::default();
        let core = Self {
            replica: Mutex::default(),
            released_rows: AtomicU64::default(),
            observations: observed::Channels::new(program.parts().observed),
            readings: Arc::clone(&readings),
            memo: Arc::new(Mutex::new(MemoStore::new(
                *config.engine.memo_policy(),
                rel.readings(),
                readings,
            ))),
            ticking: Mutex::default(),
            worker_schedules: Mutex::default(),
            standing_bindings: Mutex::default(),
            rel,
            program,
            lowered,
            config,
            installed,
            occupied: Occupancy::default(),
        };
        // The main branch is born with the protection the program's rules
        // declare for "main"; an administrator's later change stands.
        core.initialize_main()?;
        let core = Arc::new(core);
        core.install_families()?;
        Ok(core)
    }

    fn initialize_main(&self) -> Result<(), Error> {
        let protection = self.program.protection_for("main");
        if protection != worth_authz::BranchProtection::open() {
            self.rel.initialize_main(protection)?;
        }
        Ok(())
    }
}

impl<P> Home<P> {
    /// The home's clock now: the instant grant windows, live cutoffs and
    /// commit records are decided against.
    #[inline]
    pub fn clock(&self) -> Result<Timestamp, Error> {
        self.core.now()
    }

    /// The id this home was opened under. A fork or restored child has another.
    #[inline]
    pub fn home_id(&self) -> worth_id::HomeId {
        self.core.rel.home_id()
    }

    /// The recovery epoch this open stamps under. Every reopen begins a later one.
    #[inline]
    pub fn recovery_epoch(&self) -> worth_id::RecoveryEpoch {
        self.core.rel.epoch()
    }

    /// The checked program this home runs.
    #[inline]
    pub fn program(&self) -> &ProgramDecl {
        &self.core.program
    }

    /// The home's storage: page cache, budget, blob reclamation and scrub.
    #[inline]
    pub fn storage(&self) -> HomeStorage<'_>
    where
        P: WorthProgram,
    {
        HomeStorage::new(&self.core)
    }

    /// The home-wide governance plane: principals, groups, grants and
    /// branch protection. None of it rewinds with a branch.
    #[inline]
    pub fn governance(&self) -> Governance<'_>
    where
        P: WorthProgram,
    {
        Governance::new(&self.core)
    }

    /// What the tier-two memo holds and has reused since the home opened.
    #[inline]
    pub fn memo_stats(&self) -> Result<MemoStats, Error> {
        Ok(self.core.memo.lock()?.stats())
    }

    /// Stop selected producer measurements and discard their counters.
    /// The resident memo and its lifetime totals are unchanged.
    #[inline]
    pub fn reset_producer_stats(&self) -> Result<(), Error>
    where
        P: WorthProgram,
    {
        self.core.reset_producer_stats()
    }

    /// The live holders of this home, by role.
    #[inline]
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
    #[inline]
    pub fn close(&self) -> Result<(), Error>
    where
        P: WorthProgram,
    {
        Ok(self.core.rel.close()?)
    }

    /// Writes a checkpoint, so a reopen replays only what follows it.
    #[inline]
    pub fn checkpoint(&self) -> Result<u64, Error>
    where
        P: WorthProgram,
    {
        Ok(self.core.rel.checkpoint()?)
    }

    /// Durably advances the on-disk `durable_tail` floor to the synced WAL tip.
    /// Call before opening an external read-only snapshot when configured with
    /// [`crate::TailFence::WalDurable`].
    #[inline]
    pub fn fence_tail(&self) -> Result<u64, Error>
    where
        P: WorthProgram,
    {
        Ok(self.core.rel.fence_tail()?)
    }

    /// The media's operation counters since the home opened: syncs,
    /// writes and reads.
    #[inline]
    pub fn media_counters(&self) -> MediaCounterSnapshot {
        self.core.rel.media_counters()
    }
}

impl crate::home::Core {
    fn reset_producer_stats(self: &std::sync::Arc<Self>) -> Result<(), Error> {
        self.memo.lock()?.samples = crate::memo::Samples::new();
        self.rel.schema().reset_settlement_stats();
        Ok(())
    }
}
