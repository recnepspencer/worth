//! Shared open-home state, fenced read/write doors, and runtime seams.

mod answers;
mod backup;
mod cases;
mod fenced;
mod log;
pub(crate) mod observed;
mod ops_types;
mod pinned;
mod recipe;
mod records;
mod replica;
mod schedules;
mod seams;
mod standing;
mod standing_binding;

use std::collections::BTreeSet;
use std::sync::{atomic::AtomicU64, Arc, Mutex};

use worth_authz::BranchOperation;
use worth_home::OpenReport;
use worth_id::BranchId;
use worth_query_decl::{ProgramDecl, WorthProgram};
use worth_query_settle::{Lowered, SettlementBindings};
use worth_relational::{InitialOwner, Reader, MAIN};
use worth_store::{Media, StoreSource};
use worth_value::Timestamp;

pub use answers::{
    asking_basis, asking_branch, asking_evidence, asking_family, asking_into_family, asking_new,
    asking_question, asking_set_family, asking_set_value, asking_until, asking_value, read_part,
    supplying_into_parts, supplying_new, supplying_push_part, AnswerChecks, AnswerRejection,
    Asking, BoundPart, Supplying, UploadedParts,
};
pub use backup::{
    audit_publications, backup_archive_mut, inspect_audit, verified_prefix_parts, BackupArchive,
    Coverage, InstalledRelease, TimeSelection, VerifiedBase, VerifiedPrefix,
};
pub use cases::{CaseProducer, Cases, Installed};
pub use fenced::{discloses_alike, DisclosureFingerprint, Fenced, InspectionRevision, Mark};
pub use log::{
    history_page, page as commit_log_page, session_history_page, CommitLogPage, CommitRecord,
};
pub use observed::ObservedValue;
pub use ops_types::{
    BrokenPick, Gap, LiveId, LiveStats, NeighborBatch, PairQuery, Picked, ProtectedBranch,
    QueryPlan, SignedMergeReceipt, SignedMergeStatus, SignedTotal, TagChange, WalkRelation,
};
pub use pinned::{again, FieldRevision, Pinned};
pub use recipe::{
    ends_request, head_decides, passing, Asks, Call, Evidence, Question, Recipe, Recipes,
    Run as RecipeRun,
};
pub use records::{
    corrupt, durable_layout, governance_record_write, program_space, read_keyed, record_of,
    scan_keyed, scan_keyed_filtered, write_expiring_keyed, write_keyed, KeyedScan,
    PlatformRecordGrant,
};
pub use replica::{ReadReplica, ReplicaConnection, ReplicaRow, ReplicaSite, ReplicaSource, Route};
pub use schedules::{
    action_id, run_schedules, schedulable, schedule_id, schedule_result, Bindings, Handler,
    ScheduleRegistration, ScheduleRegistry,
};
pub use seams::{
    case_output_from_confined, case_output_into_row, CaseCallback, CaseOutput, ChangesDriver,
    EffectField, FamilyInspector, LiveFoldDriver, LiveSettledDriver, RawSettledDelta,
    RawSettledFrame, RawSettledPage, RecordWatchPoller, RuntimeBranchesOps, RuntimeCaseBuilder,
    RuntimeCommitted, RuntimeComputeOps, RuntimeConflictReviewOps, RuntimeDraft, RuntimeDraftOps,
    RuntimeGovernanceTx, RuntimeHome, RuntimeHomeReview, RuntimeLive, RuntimeLiveGroup,
    RuntimeQueryPage, RuntimeReadOps, RuntimeReadiness, RuntimeRecipeBuilder,
    RuntimeRefTransaction, RuntimeRefTxOps, RuntimeScheduleWrite, RuntimeSession,
    RuntimeSessionOps, RuntimeSessionSupply, RuntimeSnapshot, SignedPlanState, StagedSignedState,
};
pub use standing::{Occupancy, Retiring, Standing};
pub use standing_binding::{StandingBinding, StandingBindings};

use crate::config::HomeConfig;
use crate::memo::{MemoStore, ReadingStats, Samples};
use crate::Error;

/// Canonical recovery release digest for `(program, deployment)`.
pub fn backup_release(program: &ProgramDecl, deployment: [u8; 32]) -> [u8; 32] {
    worth_home::recovery_release(program.name(), program.version(), deployment)
}

/// Everything one open home shares across its sessions, snapshots, and ops handles.
// v2-guard: plain-data
pub struct Core {
    pub rel: worth_home::Home,
    pub installed: Installed,
    pub program: ProgramDecl,
    pub lowered: Arc<Lowered>,
    pub config: HomeConfig,
    observations: observed::Channels,
    pub released_rows: AtomicU64,
    pub replica: Mutex<replica::Routes>,
    /// Where live sessions stand.
    pub occupied: Occupancy,
    /// Reading counters shared with the memo store.
    pub readings: Arc<Mutex<ReadingStats>>,
    /// The tier-two memo's resident outputs, within the configured budget.
    pub memo: Arc<Mutex<MemoStore>>,
    /// Branches whose schedules are ticking now.
    pub ticking: Mutex<BTreeSet<BranchId>>,
    /// Weak reference to the active worker's schedule registry.
    pub worker_schedules: Mutex<std::sync::Weak<ScheduleRegistry>>,
    /// Directories this home publishes standing to as their provider.
    pub standing_bindings: Mutex<Vec<StandingBinding>>,
    /// Installed family custody hook supplied by `worth-query-host`.
    family_installer: FamilyInspector,
}

impl Core {
    /// Engine configuration owned by this core.
    #[inline]
    pub fn engine_config(&self) -> &worth_home::HomeConfig {
        &self.config.engine
    }

    /// Query policy owned by this core.
    #[inline]
    pub fn query_policy(&self) -> &crate::QueryPolicy {
        &self.config.query
    }

    /// Execution profile owned by this core.
    #[inline]
    pub fn execution_profile(&self) -> &crate::ExecutionProfile {
        &self.config.execution
    }

    /// Cursor key owned by this core.
    #[inline]
    pub fn cursor_key(&self) -> &crate::CursorKey {
        &self.config.cursor_key
    }

    /// Lower program `P` against `config` and `bound`.
    pub fn lower<P: WorthProgram>(
        config: &HomeConfig,
        bound: &SettlementBindings,
        installed: Option<&mut Installed>,
    ) -> Result<(ProgramDecl, Lowered), Error> {
        bound.finish_governed::<P, Error>(config.transitions, |program| {
            if let Some(installed) = installed {
                installed.admit(program)?;
            }
            config.check(program)
        })
    }

    /// Open a home from `source`, attaching all runtime state and installing
    /// family custody through `family_installer`.
    pub fn open(
        source: StoreSource,
        prepared: (ProgramDecl, Lowered),
        config: HomeConfig,
        installed: Installed,
        owner: Option<InitialOwner>,
        family_installer: FamilyInspector,
    ) -> Result<(Arc<Self>, OpenReport), Error> {
        let (program, lowered) = prepared;
        let (rel, report) = worth_home::Home::open_from(
            source,
            lowered.schema().clone(),
            config
                .relational()
                .archive_program(program.name(), program.version()),
            owner,
        )?;
        Ok((
            Self::attach(
                rel,
                program,
                Arc::new(lowered),
                config,
                installed,
                family_installer,
            )?,
            report,
        ))
    }

    /// Attach an already opened `worth_home::Home` into a runtime `Core`.
    pub fn attach(
        rel: worth_home::Home,
        program: ProgramDecl,
        lowered: Arc<Lowered>,
        config: HomeConfig,
        installed: Installed,
        family_installer: FamilyInspector,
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
            family_installer,
        };
        core.initialize_main()?;
        let core = Arc::new(core);
        (core.family_installer)(&core)?;
        Ok(core)
    }

    /// Fork this open home onto fresh `media` under `config`.
    pub fn environment_fork(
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
            self.family_installer,
        )?;
        Ok((core, report))
    }

    fn initialize_main(&self) -> Result<(), Error> {
        let protection = self.program.protection_for("main");
        if protection != worth_authz::BranchProtection::open() {
            self.rel.initialize_main(protection)?;
        }
        Ok(())
    }

    /// Refuse new work before callbacks. Each publication rechecks its own fence.
    pub fn require_open(&self) -> Result<(), Error> {
        match worth_relational::Fence::HolderEntry.admits(self.rel.lifecycle()) {
            false => Err(worth_relational::Error::HomeClosed.into()),
            true => Ok(()),
        }
    }

    /// The one authenticated write door into the spine.
    pub fn open_tx(&self, branch: BranchId, actor: Reader) -> Result<worth_relational::Tx, Error> {
        self.require_open()?;
        Ok(self.rel.begin(branch, Some(actor))?)
    }

    /// The home-plane door: opens a transaction bound to no principal on `MAIN`.
    pub fn open_home_tx(&self) -> Result<worth_relational::Tx, Error> {
        self.require_open()?;
        Ok(self.rel.begin(MAIN, None)?)
    }

    /// Refuse shared writes and calls into external custody before they start.
    pub fn require_live(&self, branch: BranchId) -> Result<(), Error> {
        if !self.rel.branch(branch)?.is_live() {
            return Err(worth_relational::Error::EffectPosture { branch }.into());
        }
        Ok(())
    }

    /// Whether `branch` is speculative: memory-only, or an unadopted gesture.
    pub fn speculative(&self, branch: BranchId) -> Result<bool, Error> {
        Ok(self.rel.branch(branch)?.is_speculative())
    }

    /// Refuses when `branch`'s protection forbids `operation`.
    pub fn permits(&self, branch: BranchId, operation: BranchOperation) -> Result<(), Error> {
        Ok(self.rel.protection(branch)?.require(operation, branch)?)
    }

    /// The home's clock now.
    pub fn now(&self) -> Result<Timestamp, Error> {
        Ok(self.rel.clock()?)
    }

    /// Stop selected producer measurements and discard their counters.
    pub fn reset_producer_stats(&self) -> Result<(), Error> {
        self.memo.lock()?.samples = Samples::new();
        self.rel.schema().reset_settlement_stats();
        Ok(())
    }

    /// Run one governance-plane home transaction with OCC retry.
    pub fn govern_raw<R, E: From<Error>>(
        self: &Arc<Self>,
        mut write: impl FnMut(&mut worth_relational::Tx) -> Result<R, E>,
    ) -> Result<(R, worth_home::Receipt), E> {
        for _ in 0..worth_relational::DEFAULT_RACE_RETRY_LIMIT {
            let mut tx = self.open_home_tx()?;
            let answer = write(&mut tx)?;
            let outcome = self.rel.commit(tx);
            if let worth_home::CommitOutcome::ProvenNoEffect(error) = &outcome
                && error.is_lost_race()
            {
                continue;
            }
            return Ok((answer, outcome.into_result().map_err(Error::from)?));
        }
        Err(Error::contended(worth_relational::DEFAULT_RACE_RETRY_LIMIT).into())
    }
}

impl Core {
    /// Locate a declared reduction's `(slot, aspect)` on this home's lowered schema.
    pub fn reduction_slot<R: worth_query_decl::lowering::WorthReduction>(
        &self,
    ) -> Result<(usize, worth_id::SchemaAspectId), Error> {
        let name = R::NAME;
        if let Some((aspect, logical, slot)) = self.lowered.index(name)?.reduction()
            && self.program.parts().reductions.get(logical)
                == Some(&worth_query_decl::lowering::ReductionDecl::of::<R>())
        {
            return Ok((slot, aspect));
        }
        Err(Error::unsupported(name, "foreign reduction"))
    }

    pub fn admission_work(&self) -> worth_exec::Work {
        self.issue_work(
            self.config.execution.managed_jobs,
            worth_exec::CancellationSource::new().token(),
        )
    }

    pub fn review_work(&self) -> worth_exec::Work {
        self.issue_work(
            self.config.execution.merge_reviews,
            worth_exec::CancellationSource::new().token(),
        )
    }

    pub fn issue_work(
        &self,
        budget: worth_exec::ExecutionBudget,
        stop: worth_exec::CancellationToken,
    ) -> worth_exec::Work {
        self.lowered.confinement().track_work(
            self.config
                .engine
                .worker_pool()
                .issue_root_work(budget, stop),
        )
    }
}
