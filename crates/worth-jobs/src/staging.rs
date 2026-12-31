//! Staging-branch admission: a quarantined job's result or webhook's event
//! lands on an intake branch of its own, forked from the target under a name
//! its job attempt or delivery decides, so a retry finds it. The intake
//! steward forks and deletes intakes. A fork copies every grant on the target
//! but the rights to commit, merge, approve, fork, protect or break glass,
//! so the admitting principal, granted to commit on its intake alone, is
//! the only one that can change it; it holds nothing on the target that could
//! write it, merge into it or approve for it. A policy bounds how many
//! intakes stand open: branch ids only grow, so an intake that finds as
//! many forked before it as the policy allows deletes itself, and racing
//! intakes never exceed the bound. An intake lands on the target only once its
//! job's or delivery's record names it, through a governed merge, and goes
//! when it lands or is rejected.
mod land;

use worth_query_decl::lowering::ProgramScope;
use worth_query_decl::lowering::{ApprovalTrigger, Bypass};
use worth_query_decl::{Ability, EntityId, Rights, WorthProgram};
use worth_query_host::{
    Acted, BranchId, Error as HomeError, GovernanceTx, Grant, GrantTarget, Home, RefTransaction,
    ReviewedHead, Session,
};

use crate::{Error, StagingPolicy};

use worth_query_ops::{
    OpsGovernanceTxExt, OpsSessionBranchesExt, OpsSessionExt, DEFAULT_RACE_RETRY_LIMIT,
};

/// The principal that forks and deletes intakes.
const STEWARD: &[u8] = b"worth.jobs.intake.steward";

/// What a staged principal may never hold on the target: a right that writes
/// it, merges into it, approves for it, changes its protection or breaks
/// glass on it.
const ESCAPES: Rights = Rights::NONE
    .with(Ability::Commit)
    .with(Ability::Write)
    .with(Ability::Merge)
    .with(Ability::Approve)
    .with(Ability::Protect)
    .with(Ability::BreakGlass);

/// What no fork copies to an intake: every branch right but to enter and
/// delete it, so only its agent's own grant commits there.
const UNCOPIED: Rights =
    Rights::BRANCH_LIFECYCLE.without(Rights::NONE.with(Ability::Enter).with(Ability::Delete));

/// A competing call owns this intake until its receipt lands or it fails.
/// Only a settled write may advance the record. A busy intake stays open.
pub(crate) enum IntakeWrite {
    Settled,
    Busy,
}

/// One open intake and the grant its admitting principal commits on.
pub(crate) struct Intake {
    pub branch: BranchId,
    origin: BranchId,
    pub agent: EntityId,
    pub grant: EntityId,
    name: String,
}

impl Intake {
    pub(crate) fn name(&self) -> &str {
        &self.name
    }
}

/// Whether intake `name`, branch `branch`, of `policy` is the one its
/// job's or delivery's record names, read in the governance commit that
/// would retire or land it.
pub(crate) type Recorded<P> =
    fn(&mut GovernanceTx<'_, P>, StagingPolicy, &str, BranchId) -> Result<Option<BranchId>, Error>;

/// Attaches atomic record settlement onto a landing `RefTransaction`.
pub(crate) type OnLand<P> = for<'s> fn(
    &Home<P>,
    RefTransaction<'s, P>,
    StagingPolicy,
    &str,
    BranchId,
) -> Result<RefTransaction<'s, P>, Error>;

/// Atomically closes exact intake `BranchId` on `Home<P>` and settles its record.
pub(crate) type OnReject<P> =
    fn(&Home<P>, &Session<P>, StagingPolicy, &str, BranchId) -> Result<(), Error>;

/// The intake branches of one open home. Clones share it.
pub struct Intakes<P: ProgramScope> {
    home: Home<P>,
    steward: EntityId,
    recorded: Recorded<P>,
    on_land: OnLand<P>,
    on_reject: OnReject<P>,
}

impl<P: ProgramScope> Clone for Intakes<P> {
    fn clone(&self) -> Self {
        Self {
            home: self.home.clone(),
            steward: self.steward,
            recorded: self.recorded,
            on_land: self.on_land,
            on_reject: self.on_reject,
        }
    }
}

impl<P: WorthProgram> Intakes<P> {
    /// Register the intake steward. Its target can predate this host.
    pub(crate) fn open(
        home: Home<P>,
        recorded: Recorded<P>,
        on_land: OnLand<P>,
        on_reject: OnReject<P>,
    ) -> Result<Self, Error> {
        let steward = home.govern(|tx| tx.set_principal(STEWARD, true))?.0;
        Ok(Self {
            home,
            steward,
            recorded,
            on_land,
            on_reject,
        })
    }

    pub(super) fn session(&self) -> Result<Session<P>, Error> {
        Ok(self.home.session(self.steward)?)
    }

    /// Refuses unless `policy` holds and no allow grant reaching `agent`,
    /// its own or a group's, gives it a right on the target that escapes the
    /// quarantine. Its intake commits decide its grant there again.
    pub(crate) fn require_quarantined(
        &self,
        policy: StagingPolicy,
        agent: EntityId,
        origin: BranchId,
    ) -> Result<(), Error> {
        self.home
            .govern_read(|g| self.check_quarantine(g, policy, agent, origin))
    }

    pub(crate) fn check_quarantine(
        &self,
        g: &mut GovernanceTx<'_, P, false>,
        policy: StagingPolicy,
        agent: EntityId,
        origin: BranchId,
    ) -> Result<(), Error> {
        policy.validate()?;
        let protection = g.protection(origin)?;
        let declared = protection.policy().and_then(|id| {
            self.home
                .program()
                .parts()
                .policies
                .iter()
                .find(|p| p.id() == id)
        });
        let mandatory = declared.is_some_and(|p| {
            p.approvals().iter().any(|rule| {
                crate::kernel::mandatory_vote(
                    rule.trigger() == ApprovalTrigger::Always,
                    rule.bypass() != Bypass::Never,
                    rule.quorum().requires_voter(),
                )
            })
        });
        if !crate::kernel::quarantine_quorum(
            policy.require_quorum,
            protection.requires_distinct_approver(),
            mandatory,
        ) {
            return Err(Error::InvalidConfig);
        }
        let held = g.may_ever_hold(agent)?;
        let escapes = held.iter().any(|(target, rights)| {
            *target == GrantTarget::Branch(origin) && !rights.intersect(ESCAPES).is_empty()
        });
        match escapes {
            true => Err(Error::StagingOverPrivileged),
            false => Ok(()),
        }
    }

    /// Intake `name` of `policy`, forked or found, with `agent` granted to
    /// commit on it; refused with [`Error::StagingFull`] when as many
    /// intakes as `policy` allows were forked before it, which it then
    /// retires unless its record names it.
    pub(crate) fn intake(
        &self,
        policy: StagingPolicy,
        agent: EntityId,
        origin: BranchId,
        name: String,
    ) -> Result<Intake, Error> {
        // Provision only the dispatch origin. The normal fork still checks
        // that branch's protection and the steward's effective rights.
        let rights = Rights::of(&[Ability::Enter, Ability::Read, Ability::Fork]);
        let target = GrantTarget::Branch(origin);
        self.home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(STEWARD),
                self.steward,
                rights,
                target,
            ))
        })?;
        let steward = self.session()?;
        steward.branches().switch(origin)?;
        let branch = match steward.branches().lookup(&name) {
            Ok(branch) => branch,
            Err(error) if error.code() == "HOST_BRANCH_NAME_UNKNOWN" => {
                self.fork(&steward, policy, &name)?
            }
            Err(error) => return Err(error.into()),
        };
        let (grant, deletes) = self.grant_ids(&name);
        let (target, recorded) = (GrantTarget::Branch(branch), self.recorded);
        // Once its record names it the intake stays sealed: a late call
        // that passed its checks before the record landed grants nothing.
        self.home.govern(|g| {
            if recorded(g, policy, &name, branch)?.is_none() {
                let commits = Rights::of(&[Ability::Enter, Ability::Commit]);
                g.grant(&Grant::allow(grant, agent, commits, target))?;
            }
            let delete = Rights::of(&[Ability::Delete]);
            Ok::<_, Error>(g.grant(&Grant::allow(deletes, self.steward, delete, target))?)
        })?;
        let open = steward.branches().list(&policy.scope())?;
        if open.iter().filter(|(_, b)| *b < branch).count() >= usize::from(policy.max_open_branches)
        {
            self.discard(policy, (&name, branch))?;
            return Err(Error::StagingFull);
        }
        Ok(Intake {
            origin,
            branch,
            agent,
            grant,
            name,
        })
    }

    fn grant_ids(&self, name: &str) -> (EntityId, EntityId) {
        let agent =
            worth_query_host::grant_named(format!("worth.jobs.intake.agent\0{name}").as_bytes());
        let steward =
            worth_query_host::grant_named(format!("worth.jobs.intake.steward\0{name}").as_bytes());
        (agent, steward)
    }

    fn fork(
        &self,
        steward: &Session<P>,
        policy: StagingPolicy,
        name: &str,
    ) -> Result<BranchId, Error> {
        let open = steward.branches().list(&policy.scope())?.len();
        if open >= usize::from(policy.max_open_branches) {
            return Err(Error::StagingFull);
        }
        match steward.branches().create_withholding(name, UNCOPIED) {
            Err(error) if error.code() == "HOST_BRANCH_NAME_TAKEN" => {
                Ok(steward.branches().lookup(name)?)
            }
            forked => Ok(forked?),
        }
    }

    /// Retires intake `name` of `policy` unless its record names it, and
    /// seals it either way. Its agent's grant is revoked in a governance
    /// commit that reads that record, so a record naming it first keeps
    /// it, sealed, and none names it after: the commit recording it
    /// requires the grant. An unrecorded one the steward then deletes,
    /// and every grant on it goes with it. An intake already gone is left
    /// so.
    pub(crate) fn discard(
        &self,
        policy: StagingPolicy,
        (name, branch): (&str, BranchId),
    ) -> Result<(), Error> {
        let (grant, steward) = self.grant_ids(name);
        let target = GrantTarget::Branch(branch);
        let recorded = self.recorded;
        let delete = Grant::allow(
            steward,
            self.steward,
            Rights::of(&[Ability::Delete]),
            target,
        );
        let revoked = self.home.govern(|g| {
            g.revoke(target, grant)?;
            if recorded(g, policy, name, branch)?.is_some() {
                return Ok::<_, Error>(false);
            }
            g.grant(&delete)?;
            Ok(true)
        });
        match revoked {
            Ok((false, _)) => Ok(()),
            Ok((true, _)) => match self.session()?.branches().delete(name) {
                Ok(()) => Ok(()),
                Err(error) if error.code() == "HOST_BRANCH_NAME_UNKNOWN" => Ok(()),
                Err(error) => Err(error.into()),
            },
            Err(error) => self.unless_gone(name, error),
        }
    }

    /// `error`, unless intake `name` is gone: what it was refused for is
    /// then done.
    fn unless_gone(&self, name: &str, error: Error) -> Result<(), Error> {
        match self.session()?.branches().lookup(name) {
            Err(error) if error.code() == "HOST_BRANCH_NAME_UNKNOWN" => Ok(()),
            _ => Err(error),
        }
    }

    /// Whether the one commit an intake takes is on it, which only its
    /// agent can make.
    pub(crate) fn has_landed(&self, intake: &Intake) -> Result<bool, Error> {
        let steward = self.session()?;
        steward.branches().switch(intake.branch)?;
        Ok(steward.branches().divergence(intake.origin)?.ahead > 0)
    }

    /// Runs `commit`, as `agent` on `intake`, only at the intake's fork
    /// head: the head is read before it is found unmoved, so a commit that
    /// landed there since, which only the agent can make, is never made
    /// again. A change racing it runs it again, at most [`DEFAULT_RACE_RETRY_LIMIT`] times.
    pub(crate) fn at_fork_head<T>(
        &self,
        intake: &Intake,
        agent: &Session<P>,
        mut commit: impl FnMut(&ReviewedHead) -> Result<Acted<T>, Error>,
    ) -> Result<IntakeWrite, Error> {
        for _ in 0..DEFAULT_RACE_RETRY_LIMIT {
            let shown = agent.durable_shown()?;
            if self.has_landed(intake)? {
                return Ok(IntakeWrite::Settled);
            }
            match commit(shown.head()) {
                Err(Error::Home(error)) if error.is_lost_race() => {}
                Err(error) => return Err(error),
                Ok(Acted::InFlight) => return Ok(IntakeWrite::Busy),
                Ok(Acted::Replayed { .. }) => return Ok(IntakeWrite::Settled),
                Ok(other) => {
                    other.executed()?;
                    return Ok(IntakeWrite::Settled);
                }
            }
        }
        Err(Error::Home(HomeError::contended(DEFAULT_RACE_RETRY_LIMIT)))
    }

    /// Closes intake `name` to its agent once its record names it, so
    /// what is reviewed is what lands; one landed or rejected since is
    /// closed already.
    pub(crate) fn seal(&self, (name, branch): (&str, BranchId)) -> Result<(), Error> {
        let (grant, _) = self.grant_ids(name);
        let target = GrantTarget::Branch(branch);
        match self.home.govern(|tx| tx.revoke(target, grant)).map(|_| ()) {
            Ok(()) => Ok(()),
            Err(error) => self.unless_gone(name, error.into()),
        }
    }

    /// Retires every intake of `policy` whose id begins `id` and that
    /// `retire` picks, but the one its record names, which it seals.
    pub(crate) fn sweep(
        &self,
        policy: StagingPolicy,
        id: &str,
        retire: impl Fn(&str) -> bool,
    ) -> Result<(), Error> {
        let open = self.session()?.branches().list(&policy.intake_name(id))?;
        for (name, branch) in open {
            if policy.intake_id(&name).is_some_and(&retire) {
                self.discard(policy, (&name, branch))?;
            }
        }
        Ok(())
    }
}
