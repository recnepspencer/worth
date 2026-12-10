//! The home: the program lowered onto one relational home, whose holder
//! census and close fence are the spine's own, and the handles every other
//! subsystem reaches the spine through.

mod governance;
mod posture;
mod records;
mod standing;
mod storage;

use std::marker::PhantomData;
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex};

use worth_authz::{Ability, BranchOperation, GrantTarget};
use worth_id::{BranchId, EntityId};
use worth_query_decl::{ProgramDecl, WorthProgram};
use worth_relational::{HolderCensus, OpenReport, Sharing, MAIN};
use worth_store::{Media, MediaCounterSnapshot};
use worth_value::Timestamp;

pub use governance::{Governance, PrincipalId};
pub use posture::DisclosureFingerprint;
pub(crate) use posture::{AuthorityChange, PostureLedger};
pub(crate) use records::{corrupt, put_in, HostRecord, RecordTxn};
pub(crate) use standing::{Occupancy, Standing};
pub use storage::HomeStorage;

use crate::config::HomeConfig;
use crate::diagnostics::{Diagnostics, TransactionLog};
use crate::lifecycle::FrontDoorOp;
use crate::memo::{FootprintClock, MemoStats, MemoStore};
use crate::produce::ProducerRegistry;
use crate::schema::Lowered;
use crate::Error;

/// Everything one open home shares across its sessions and snapshots.
pub(crate) struct Core {
    pub(crate) rel: worth_relational::Home,
    pub(crate) program: ProgramDecl,
    pub(crate) lowered: Lowered,
    pub(crate) config: HomeConfig,
    /// How many volatile entities this process has minted.
    pub(crate) volatile: AtomicU64,
    pub(crate) transactions: Arc<Mutex<TransactionLog>>,
    /// Where live sessions stand.
    pub(crate) occupied: Occupancy,
    /// The authority lanes every disclosure posture is read from.
    pub(crate) posture: PostureLedger,
    /// Whether the policy inherits or withholds through relation edges,
    /// so branch data decides disclosure too.
    pub(crate) relation_bound: bool,
    /// The tier-two memo's resident outputs, within the configured budget.
    pub(crate) memo: Mutex<MemoStore>,
    /// The footprint versions tier-two memo keys are built from.
    pub(crate) footprints: Mutex<FootprintClock>,
    /// Serializes schedule ticks, so `fault` belongs to the tick running.
    pub(crate) ticking: Mutex<()>,
    /// The front-door refusal a schedule handler raised in this tick.
    pub(crate) fault: Mutex<Option<Error>>,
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

    /// Refuses unless `principal` holds `ability` on `branch` itself,
    /// through a grant on the branch rather than on one of its rows.
    pub(crate) fn require(
        &self,
        branch: BranchId,
        principal: EntityId,
        ability: Ability,
    ) -> Result<(), Error> {
        match self
            .rel
            .view(branch, principal, None)?
            .allows_on_branch(ability)?
        {
            true => Ok(()),
            false => Err(worth_authz::Error::MissingRight {
                principal,
                ability,
                target: GrantTarget::Branch(branch),
            }
            .into()),
        }
    }

    /// Whether `branch` is speculative: memory-only, or a gesture not yet
    /// adopted. What would outlive its rewind never runs on it.
    pub(crate) fn speculative(&self, branch: BranchId) -> Result<bool, Error> {
        let reference = self.rel.branch(branch)?;
        Ok(
            reference.durability() == worth_relational::DurabilityPolicy::MemoryOnly
                || reference.gesture().is_some(),
        )
    }

    /// Refuses when `branch`'s protection forbids `operation`: a change
    /// the host lands without a merge is a direct write.
    pub(crate) fn permits(
        &self,
        branch: BranchId,
        operation: BranchOperation,
    ) -> Result<(), Error> {
        let protection = self.rel.protection(branch)?;
        if protection.decide(operation).is_allowed() {
            return Ok(());
        }
        Err(match operation {
            BranchOperation::DirectWrite => worth_authz::Error::DirectWriteForbidden { branch },
            BranchOperation::Delete => worth_authz::Error::DeleteForbidden { branch },
            BranchOperation::MergeAsSource => worth_authz::Error::MergeAsSourceForbidden { branch },
            BranchOperation::MergeInto => worth_authz::Error::MergeIntoForbidden { branch },
            BranchOperation::BranchFrom => worth_authz::Error::BranchFromForbidden { branch },
        }
        .into())
    }

    /// Gives a branch created as `name` the protection the program's
    /// branch rules declare for that name.
    pub(crate) fn protect_as(&self, branch: BranchId, name: &str) -> Result<(), Error> {
        let protection = self.program.protection_for(name);
        let sharing = match protection == worth_authz::BranchProtection::open() {
            true => Sharing::Private,
            false => Sharing::Shared(protection),
        };
        if self.rel.branch(branch)?.sharing() != sharing {
            self.rel.set_sharing(branch, sharing)?;
        }
        Ok(())
    }

    pub(crate) fn now(&self) -> Result<Timestamp, Error> {
        Ok(self.rel.clock()?)
    }

    /// The spine's form of `error`, raised by schedule action `id`'s
    /// handler. A row the definer may no longer see and an authorization
    /// refusal are the spine's own refusals of the definer's rights, which
    /// refuse that occurrence terminally while the branch's other
    /// schedules fire; any other front-door refusal is kept for the tick
    /// to answer.
    pub(crate) fn schedule_fault(&self, id: u64, error: Error) -> worth_relational::Error {
        if let Error::Relational(error) = error {
            return *error;
        }
        if let Error::NotFound(entity) = error {
            return worth_relational::Error::UnknownEntity(entity);
        }
        if let Error::Authz(refusal) = error {
            return worth_relational::Error::Authz(*refusal);
        }
        if let Ok(mut fault) = self.fault.lock() {
            *fault = Some(error);
        }
        worth_relational::Error::UnknownAction(id)
    }

    /// `principal`'s disclosure posture on `branch` now.
    pub(crate) fn posture(
        &self,
        principal: EntityId,
        branch: BranchId,
    ) -> Result<DisclosureFingerprint, Error> {
        Ok(self.posture.posture(principal, branch, self.now()?))
    }

    /// `posture` as a cache that reads at `commit` must key what it
    /// reuses: under a policy that inherits or withholds through relation
    /// edges, which data commits move, bound to the commit itself, so
    /// nothing is reused across a commit that might have moved an edge.
    pub(crate) fn bound_to(
        &self,
        posture: DisclosureFingerprint,
        commit: worth_id::CommitId,
    ) -> DisclosureFingerprint {
        match self.relation_bound {
            true => posture.at_commit(commit),
            false => posture,
        }
    }

    /// `principal`'s posture on `branch` now, as a reader fenced by the
    /// head's rights must compare it: under a policy that reads relation
    /// edges, bound to the branch's current head, whose edges decide what
    /// any of its commits discloses. The posture is read before the head,
    /// so a head that moves between the two moves the next comparison.
    pub(crate) fn live_posture(
        &self,
        principal: EntityId,
        branch: BranchId,
    ) -> Result<DisclosureFingerprint, Error> {
        let posture = self.posture(principal, branch)?;
        Ok(match self.relation_bound {
            true => posture.at_commit(self.rel.branch(branch)?.head()),
            false => posture,
        })
    }
}

/// One open home of program `P`. Cheap to clone; every clone shares the
/// same store, root and holders.
pub struct Home<P> {
    pub(crate) core: Arc<Core>,
    program: PhantomData<fn() -> P>,
}

impl<P> Clone for Home<P> {
    fn clone(&self) -> Self {
        Self::from_core(self.core.clone())
    }
}

impl<P> Home<P> {
    pub(crate) fn from_core(core: Arc<Core>) -> Self {
        Self {
            core,
            program: PhantomData,
        }
    }
}

impl<P: WorthProgram> Home<P> {
    /// Opens the home on `media` with the implementations `producers`
    /// gives its declared producers.
    pub(crate) fn open_with(
        media: Arc<dyn Media>,
        config: HomeConfig,
        producers: &ProducerRegistry,
    ) -> Result<(Self, OpenReport), Error> {
        let program = P::declaration()?;
        Core::open(media, program, P::authorization(), config, producers)
            .map(|(core, report)| (Self::from_core(core), report))
    }
}

impl Core {
    fn open(
        media: Arc<dyn Media>,
        program: ProgramDecl,
        authorization: worth_query_decl::BranchAuthorization,
        config: HomeConfig,
        producers: &ProducerRegistry,
    ) -> Result<(Arc<Self>, OpenReport), Error> {
        let governed = program.governed(&authorization);
        let outputs = |layouts: &_| producers.outputs(&program, layouts);
        let lowered = Lowered::lower(
            &program,
            governed.policy().clone(),
            (config.transitions, &outputs),
        )?;
        check_queries(&program, &lowered)?;
        let (rel, report) = worth_relational::Home::open_shared(
            media,
            lowered.schema.clone(),
            config.relational(),
        )?;
        let posture = PostureLedger::load(config.home, &rel)?;
        let policy = governed.policy();
        let relation_bound = !policy.inheriting().is_empty() || !policy.conflict_rules().is_empty();
        let core = Self {
            relation_bound,
            memo: Mutex::new(MemoStore::new(config.memo_budget)),
            footprints: Mutex::new(FootprintClock::default()),
            ticking: Mutex::new(()),
            fault: Mutex::new(None),
            posture,
            rel,
            program,
            lowered,
            config,
            volatile: AtomicU64::new(0),
            transactions: Arc::new(Mutex::new(TransactionLog::new())),
            occupied: Occupancy::default(),
        };
        // The main branch is born with the protection the program's rules
        // declare for "main"; an administrator's later change stands.
        if core.rel.branch(MAIN)?.sharing() == Sharing::Private {
            core.protect_as(MAIN, "main")?;
        }
        Ok((Arc::new(core), report))
    }
}

/// A query may not compare, filter or order by a field kept in a side
/// aspect (a counter or a secret): its row position holds no value.
fn check_queries(program: &ProgramDecl, lowered: &Lowered) -> Result<(), Error> {
    for query in program.parts().queries {
        if query.authority().is_none() {
            return Err(Error::unsupported(
                query.name(),
                "a query declares `ability` or `public`",
            ));
        }
        let layout = lowered.query_layout(program, query)?;
        let filtered = program
            .query_filter(query.name())
            .map(|f| f.reads().to_vec())
            .unwrap_or_default();
        let read = (query.param_decls().iter().map(|p| p.field().index()))
            .chain(query.order_decls().iter().map(|o| o.field().index()))
            .chain(filtered);
        for field in read {
            if layout.side_of(field).is_some() {
                return Err(Error::unsupported(query.name(), "a query reads a Counter or secret field, kept in its own aspect; read it per row instead"));
            }
        }
    }
    Ok(())
}

impl<P> Home<P> {
    /// The home's clock now: the instant grant windows, live cutoffs and
    /// commit records are decided against.
    pub fn clock(&self) -> Result<Timestamp, Error> {
        self.core.now()
    }

    /// The checked program this home runs.
    pub fn program(&self) -> &ProgramDecl {
        &self.core.program
    }

    /// The home's diagnostic feeds.
    pub fn diagnostics(&self) -> Diagnostics {
        Diagnostics::new(self.core.transactions.clone())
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

    /// The live holders of this home, by role.
    pub fn census(&self) -> Result<HolderCensus, Error> {
        Ok(self.core.rel.census()?)
    }

    /// Closes the home: the first call raises the spine's admission fence,
    /// so no session, snapshot, gesture, upload or commit is admitted from
    /// then on; it refuses with the census while any holder is live (never
    /// abandoning one), and once none is, seals, checkpoints and closes the
    /// home.
    pub fn close(&self) -> Result<(), Error> {
        Ok(self.core.rel.close()?)
    }

    /// Writes a checkpoint, so a reopen replays only what follows it.
    pub fn checkpoint(&self) -> Result<u64, Error> {
        Ok(self.core.rel.checkpoint()?)
    }

    /// The media's operation counters since the home opened: syncs,
    /// writes and reads.
    pub fn media_counters(&self) -> MediaCounterSnapshot {
        self.core.rel.store().media_counters()
    }
}
