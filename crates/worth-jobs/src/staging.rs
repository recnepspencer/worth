//! Staging-branch admission: a quarantined job's result or webhook's event
//! lands on an intake branch of its own, forked from `MAIN` under a name
//! its job attempt or delivery decides, so a retry finds it. The intake
//! steward forks and deletes intakes. A fork copies every grant on `MAIN`
//! but the rights to commit, merge, approve, fork, protect or break glass,
//! so the admitting principal, granted to commit on its intake alone, is
//! the only one that can change it; it holds nothing on `MAIN` that could
//! write it, merge into it or approve for it. A policy bounds how many
//! intakes stand open: branch ids only grow, so an intake that finds as
//! many forked before it as the policy allows deletes itself, and racing
//! intakes never exceed the bound. An intake lands on `MAIN` only once its
//! job's or delivery's record names it, through a governed merge, and goes
//! when it lands or is rejected.
use worth_query_decl::WorthProgram;
use worth_query_host::{
    Ability, BranchId, DurabilityPolicy, EntityId, Error as HomeError, ExpectedHeadToken,
    ForkGrantCeiling, GovernanceTx, Grant, GrantTarget, Home, MergeApproval, PrincipalId, Receipt,
    Resolutions, Rights, Session, MAIN,
};

use crate::{Error, StagingPolicy};

/// How often an intake commit runs again when a change races it.
const RACES: usize = 8;

/// The refusals of a commit that lost a race and wrote nothing.
const LOST: [&str; 4] = [
    "REL_HEAD_MOVED",
    "REL_CONFLICT_READ_SET",
    "REL_CONFLICT_WRITE_WRITE",
    "REL_CONFLICT_REWOUND",
];

/// The principal that forks and deletes intakes.
const STEWARD: &[u8] = b"worth.jobs.intake.steward";

/// What a staged principal may never hold on `MAIN`: a right that writes
/// it, merges into it, approves for it, changes its protection or breaks
/// glass on it.
const ESCAPES: [Ability; 6] = [
    Ability::Commit,
    Ability::Write,
    Ability::Merge,
    Ability::Approve,
    Ability::Protect,
    Ability::BreakGlass,
];

/// What no fork copies to an intake: every branch right but to enter and
/// delete it, so only its agent's own grant commits there.
const UNCOPIED: Rights =
    Rights::BRANCH_LIFECYCLE.without(Rights::NONE.with(Ability::Enter).with(Ability::Delete));

/// One open intake and the grant its admitting principal commits on.
pub(crate) struct Intake {
    pub branch: BranchId,
    pub agent: PrincipalId,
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
    fn(&mut GovernanceTx<'_, P>, StagingPolicy, &str, BranchId) -> Result<bool, Error>;

/// The intake branches of one open home. Clones share it.
pub struct Intakes<P> {
    home: Home<P>,
    steward: PrincipalId,
    recorded: Recorded<P>,
}

impl<P> Clone for Intakes<P> {
    fn clone(&self) -> Self {
        Self {
            home: self.home.clone(),
            steward: self.steward,
            recorded: self.recorded,
        }
    }
}

impl<P: WorthProgram> Intakes<P> {
    /// Registers the steward with `Enter`, `Read` and `Fork` on `MAIN`;
    /// `recorded` tells an intake its record names.
    pub(crate) fn open(home: Home<P>, recorded: Recorded<P>) -> Result<Self, Error> {
        let g = home.governance();
        let steward = g.register_principal(STEWARD)?;
        let rights = Rights::of(&[Ability::Enter, Ability::Read, Ability::Fork]);
        let main = GrantTarget::Branch(MAIN);
        g.grant(&Grant::allow(g.grant_id(STEWARD), steward, rights, main))?;
        Ok(Self {
            home,
            steward,
            recorded,
        })
    }

    fn session(&self) -> Result<Session<P>, Error> {
        Ok(self.home.session(self.steward)?)
    }

    /// Refuses an invalid `policy`, one requiring a quorum when `MAIN`'s
    /// protection demands no approver beyond the merging principal, and
    /// any while `MAIN` forbids direct writes: the job's and delivery's
    /// records are kept by commits on `MAIN` that such a protection
    /// refuses, so the setup fails here rather than mid-admission.
    pub(crate) fn require_policy(&self, policy: StagingPolicy) -> Result<(), Error> {
        policy.validate()?;
        let main = self.home.governance().protection(MAIN)?;
        let demands = main.requires_distinct_approver() || main.policy().is_some();
        match (!policy.require_quorum || demands) && !main.forbids_direct_writes() {
            true => Ok(()),
            false => Err(Error::InvalidConfig),
        }
    }

    /// Refuses unless `policy` holds and no allow grant reaching `agent`,
    /// its own or a group's, gives it a right on `MAIN` that escapes the
    /// quarantine. Its intake commits decide its grant there again.
    pub(crate) fn require_quarantined(
        &self,
        policy: StagingPolicy,
        agent: PrincipalId,
    ) -> Result<(), Error> {
        self.require_policy(policy)?;
        let main = GrantTarget::Branch(MAIN);
        let deny = Grant::deny(EntityId::from_le_bytes([0; 16]), agent, Rights::NONE, main);
        let escapes = |grant: &Grant| {
            grant.target() == main
                && grant.effect() != deny.effect()
                && ESCAPES.iter().any(|&a| grant.rights().contains(a))
        };
        match self
            .home
            .governance()
            .grants_reaching(agent)?
            .iter()
            .any(escapes)
        {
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
        agent: PrincipalId,
        name: String,
    ) -> Result<Intake, Error> {
        let steward = self.session()?;
        let branch = match steward.branches().lookup(&name) {
            Ok(branch) => branch,
            Err(HomeError::BranchName { exists: false }) => self.fork(&steward, policy, &name)?,
            Err(error) => return Err(error.into()),
        };
        let (grant, deletes) = self.grant_ids(&name);
        let (target, recorded) = (GrantTarget::Branch(branch), self.recorded);
        // Once its record names it the intake stays sealed: a late call
        // that passed its checks before the record landed grants nothing.
        self.home.govern(|g| {
            if !recorded(g, policy, &name, branch)? {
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
            branch,
            agent,
            grant,
            name,
        })
    }

    fn grant_ids(&self, name: &str) -> (EntityId, EntityId) {
        let g = self.home.governance();
        let agent = g.grant_id(format!("worth.jobs.intake.agent\0{name}").as_bytes());
        let steward = g.grant_id(format!("worth.jobs.intake.steward\0{name}").as_bytes());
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
        // Every right the program can hold: an undeclared domain ability
        // is never held, so a fork copying the declared ones copies all.
        let every = Rights::of(&Ability::ALL).union(self.home.program().domain_rights());
        let ceiling = ForkGrantCeiling::at_most(every.without(UNCOPIED));
        let durable = DurabilityPolicy::PowerLossDurable;
        match steward.branches().fork(name, durable, ceiling) {
            Err(HomeError::BranchName { exists: true }) => Ok(steward.branches().lookup(name)?),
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
            if recorded(g, policy, name, branch)? {
                return Ok::<_, Error>(false);
            }
            g.grant(&delete)?;
            Ok(true)
        });
        match revoked {
            Ok(false) => Ok(()),
            Ok(true) => match self.session()?.branches().delete(name) {
                Ok(()) | Err(HomeError::BranchName { exists: false }) => Ok(()),
                Err(error) => Err(error.into()),
            },
            Err(error) => self.unless_gone(name, error),
        }
    }

    /// `error`, unless intake `name` is gone: what it was refused for is
    /// then done.
    fn unless_gone(&self, name: &str, error: Error) -> Result<(), Error> {
        match self.session()?.branches().lookup(name) {
            Err(HomeError::BranchName { exists: false }) => Ok(()),
            _ => Err(error),
        }
    }

    /// Runs `commit`, as `agent` on `intake`, only at the intake's fork
    /// head: the head is read before it is found unmoved, so a commit that
    /// landed there since, which only the agent can make, is never made
    /// again. A change racing it runs it again, at most [`RACES`] times.
    pub(crate) fn at_fork_head(
        &self,
        intake: &Intake,
        agent: &Session<P>,
        mut commit: impl FnMut(ExpectedHeadToken) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let steward = self.session()?;
        steward.branches().switch(intake.branch)?;
        let mut raced = Error::Home(HomeError::HeadMoved {
            branch: intake.branch,
        });
        for _ in 0..RACES {
            let expected = agent.durable_expected_head()?;
            if steward.branches().divergence(MAIN)?.ahead > 0 {
                return Ok(());
            }
            match commit(expected) {
                Err(Error::Home(error)) if LOST.contains(&error.spec().code) => {
                    raced = Error::Home(error);
                }
                done => return done,
            }
        }
        Err(raced)
    }

    /// Closes intake `name` to its agent once its record names it, so
    /// what is reviewed is what lands; one landed or rejected since is
    /// closed already.
    pub(crate) fn seal(&self, (name, branch): (&str, BranchId)) -> Result<(), Error> {
        let (grant, _) = self.grant_ids(name);
        let target = GrantTarget::Branch(branch);
        match self.home.governance().revoke(target, grant) {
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

    /// Every open intake of `policy`, in name order.
    pub fn open_intakes(&self, policy: StagingPolicy) -> Result<Vec<(String, BranchId)>, Error> {
        Ok(self.session()?.branches().list(&policy.scope())?)
    }

    fn name_of(&self, policy: StagingPolicy, branch: BranchId) -> Result<String, Error> {
        let open = self.open_intakes(policy)?;
        let found = open.into_iter().find(|(_, b)| *b == branch);
        Ok(found.ok_or(Error::UnknownIntake)?.0)
    }

    /// Merges intake `branch` of `policy` into `MAIN`, where `lander`'s
    /// session stands, by `resolutions` and the plan `approval` approved,
    /// then deletes it. Refused with [`Error::UnknownIntake`] unless its
    /// job's or delivery's record names it. `MAIN`'s protection decides
    /// the merge at its fence; a policy requiring a quorum also refuses,
    /// before anything moves, unless a principal other than the lander
    /// approved the plan.
    pub fn land(
        &self,
        policy: StagingPolicy,
        lander: &Session<P>,
        (branch, resolutions): (BranchId, &Resolutions),
        approval: Option<&MergeApproval>,
    ) -> Result<Receipt, Error> {
        if lander.branch()? != MAIN {
            return Err(Error::InvalidConfig);
        }
        let name = self.name_of(policy, branch)?;
        let recorded = self.recorded;
        if !self.home.govern(|g| recorded(g, policy, &name, branch))? {
            return Err(Error::UnknownIntake);
        }
        let distinct = approval.is_some_and(|a| a.approver() != lander.principal());
        if policy.require_quorum && !distinct {
            return Err(Error::QuorumRequired);
        }
        let digest = approval.map(MergeApproval::digest);
        let receipt = lander
            .branches()
            .merge_branch(branch, resolutions, digest, approval)?;
        // A sweep racing the merge may have deleted it already.
        match self.session()?.branches().delete(&name) {
            Ok(()) => Ok(receipt),
            Err(error) => self.unless_gone(&name, error.into()).map(|()| receipt),
        }
    }

    /// Rejects intake `branch` of `policy`: `reviewer` deletes it, as a
    /// principal holding `Delete` on it, which a `Delete` grant on `MAIN`
    /// carries into every intake. Nothing of it reaches `MAIN`; one its
    /// record does not name yet never will, its agent's grant gone with it.
    pub fn reject(
        &self,
        policy: StagingPolicy,
        reviewer: &Session<P>,
        branch: BranchId,
    ) -> Result<(), Error> {
        let name = self.name_of(policy, branch)?;
        Ok(reviewer.branches().delete(&name)?)
    }
}
