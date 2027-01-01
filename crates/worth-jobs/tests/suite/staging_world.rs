//! The purchase desk with quarantined intake: an importer workload whose
//! results land only on intake branches, a reviewer who approves merges
//! into `MAIN` and a lead who lands or rejects them.
use std::sync::mpsc::{self, Receiver};
use worth_query_ops::OpsGovernanceTxExt;

use worth_jobs::{
    AdmissionMode, Error, JobAdmission, JobAuthority, JobDispatch, JobId, JobOptions,
    SignedJobLease, StagingPolicy, WorthJob,
};
use worth_query_decl::lowering::{Declares, Effect};
use worth_query_decl::{Ability, BranchProtection, EntityId, PurposeId, Rights};
use worth_query_host::{Approval, BranchId, Grant, GrantTarget, Session, MAIN};
use worth_query_ops::HomeWorker;
use worth_store::FaultPlan;

use super::world::{quoted, rendered, Asks, Desk, Quote, Rendering, Test, World, LEASE, SCOPE};

pub const INTAKE_PURPOSE: PurposeId = PurposeId::new(21);

/// Lands only under an approval by someone other than the lander.
pub const QUORATE: StagingPolicy = StagingPolicy {
    branch_prefix: "intake/ai-quote",
    max_open_branches: 8,
    require_quorum: true,
};

/// Lands on the lead's word alone, eight intakes at most.
pub const BULK: StagingPolicy = StagingPolicy {
    branch_prefix: "intake/erp",
    max_open_branches: 8,
    require_quorum: false,
};

/// One intake at a time, landing on the lead's word.
pub const SINGLE: StagingPolicy = StagingPolicy {
    branch_prefix: "intake/single",
    max_open_branches: 1,
    require_quorum: false,
};

macro_rules! staged_kind {
    ($kind:ident, $destination:expr, $policy:expr) => {
        pub struct $kind;

        impl WorthJob for $kind {
            const DESTINATION: u64 = $destination;
            const OPERATION: u64 = 1;
            const PURPOSE: PurposeId = INTAKE_PURPOSE;
            const ADMISSION: AdmissionMode = AdmissionMode::StagingBranch($policy);
            type Answer = Rendering;
        }
    };
}

staged_kind!(Extract, 0x4149_0001, QUORATE);
staged_kind!(Import, 0x4149_0002, BULK);
staged_kind!(Single, 0x4149_0003, SINGLE);

pub struct Staging {
    pub w: World,
    /// A workload with `Enter` and `Read` on `MAIN` and rows of the scope.
    pub importer: EntityId,
    /// May approve merges into `MAIN`.
    pub rev: EntityId,
    /// May merge into `MAIN` and delete the intakes forked from it.
    pub lead: EntityId,
}

fn enroll(w: &World, name: &str, main: &[Ability], rows: &[Ability]) -> Test<EntityId> {
    let who = w
        .home
        .govern(|tx| tx.set_principal(name.as_bytes(), true))?
        .0;
    let on_main = format!("{name}@main");
    let target = GrantTarget::Branch(MAIN);
    w.home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(on_main.as_bytes()),
            who,
            Rights::of(main),
            target,
        ))
    })?;
    let scope = GrantTarget::Scope(SCOPE);
    w.home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(name.as_bytes()),
            who,
            Rights::of(rows),
            scope,
        ))
    })?;
    Ok(who)
}

impl Staging {
    pub fn new() -> Test<Self> {
        Self::on(World::new()?)
    }

    /// A desk whose storage crashes where `plan` says.
    pub fn crashing(plan: FaultPlan) -> Test<Self> {
        Self::on(World::crashing(plan)?)
    }

    /// The desk after its home crashed and opened again.
    pub fn reopen(self) -> Test<Self> {
        let Self {
            w,
            importer,
            rev,
            lead,
        } = self;
        Ok(Self {
            w: w.crash_and_reopen()?,
            importer,
            rev,
            lead,
        })
    }

    pub fn on(w: World) -> Test<Self> {
        let (read, write) = (Ability::Read, Ability::Write);
        let importer = enroll(&w, "importer", &[Ability::Enter, read], &[read, write])?;
        let rev = enroll(
            &w,
            "rev",
            &[Ability::Enter, read, Ability::Approve],
            &[read],
        )?;
        let lead_main = [Ability::Enter, read, Ability::Merge, Ability::Delete];
        let lead = enroll(&w, "lead", &lead_main, &[read, write])?;
        Ok(Self {
            w,
            importer,
            rev,
            lead,
        })
    }

    /// `MAIN` merges only under an approver other than the merging one.
    pub fn require_approval(&self) -> Test {
        let protection = BranchProtection::open().require_distinct_approver();
        Ok(worth_query_ops::OpsHome::new(&self.w.home)
            .governance()
            .protect(MAIN, protection)?)
    }

    /// Ana asks kind `K` about each quote, on `authority`; a worker
    /// serving `K` hands out their first leases.
    pub fn leases<K>(&self, quotes: &[u64], authority: JobAuthority) -> Test<Vec<SignedJobLease>>
    where
        K: Asks,
        Desk: Declares<Effect, JobDispatch<K>>,
    {
        self.attempted::<K>(quotes.iter().copied().map(Quote::of), authority, 3)
    }

    /// As [`Staging::leases`], for whole quotes, each job given
    /// `max_attempts` attempts.
    pub fn attempted<K>(
        &self,
        quotes: impl IntoIterator<Item = Quote>,
        authority: JobAuthority,
        max_attempts: u32,
    ) -> Test<Vec<SignedJobLease>>
    where
        K: Asks,
        Desk: Declares<Effect, JobDispatch<K>>,
    {
        let w = &self.w;
        let options = JobOptions {
            deadline: None,
            authority,
            timeout: LEASE,
            max_attempts,
        };
        let session = w.home.session(w.people.ana)?;
        let mut asked = 0;
        for quote in quotes {
            K::ask(&w.jobs, &session, quoted(&session, quote)?, options)?;
            asked += 1;
        }
        let (mut worker, received) = self.worker::<K>()?;
        worker.drain_due()?;
        let leases: Vec<_> = received.try_iter().collect();
        if leases.len() != asked {
            return Err("every job is leased".into());
        }
        Ok(leases)
    }

    /// A worker serving `K`, and where its leases arrive.
    pub fn worker<K>(&self) -> Test<(HomeWorker<'static, Desk>, Receiver<SignedJobLease>)>
    where
        K: WorthJob,
        Desk: Declares<Effect, JobDispatch<K>>,
    {
        let (sent, received) = mpsc::channel();
        let worker = self
            .w
            .jobs
            .serve::<K>(
                worth_query_ops::HomeWorkerBuilder::new(&self.w.home),
                move |leased| sent.send(leased.lease).map_err(|_| Error::InvalidConfig),
            )?
            .build()?;
        Ok((worker, received))
    }

    /// The bot, holding only `Enter` and `Read` on `MAIN`, acting through
    /// Ana's delegation.
    pub fn quarantined_bot(&self) -> Test<JobAuthority> {
        let rights = Rights::of(&[Ability::Enter, Ability::Read]);
        let bot = self.w.people.bot;
        self.w.home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(b"bot@main"),
                bot,
                rights,
                GrantTarget::Branch(MAIN),
            ))
        })?;
        Ok(self.w.delegated())
    }

    /// Grants `who` `rights` on `MAIN` under `label`.
    pub fn grant_main(&self, who: EntityId, label: &str, rights: &[Ability]) -> Test {
        let main = GrantTarget::Branch(MAIN);
        self.w.home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(label.as_bytes()),
                who,
                Rights::of(rights),
                main,
            ))
        })?;
        Ok(())
    }

    /// The importer's leases of one `K` job per quote.
    pub fn imported<K>(&self, quotes: &[u64]) -> Test<Vec<SignedJobLease>>
    where
        K: Asks,
        Desk: Declares<Effect, JobDispatch<K>>,
    {
        self.leases::<K>(quotes, JobAuthority::Workload(self.importer))
    }

    /// Presents `lease`'s rendering of `pages`.
    pub fn complete<K>(&self, lease: &SignedJobLease, pages: u32) -> Result<JobAdmission, Error>
    where
        K: WorthJob<Answer = Rendering>,
        Desk: Declares<Effect, JobDispatch<K>>,
    {
        let token = self.w.jobs.verify(lease)?;
        self.w.jobs.complete::<K>(token, &pages)
    }

    pub fn job(&self, lease: &SignedJobLease) -> Test<JobId> {
        Ok(self.w.jobs.verify(lease)?.job())
    }

    pub fn session(&self, who: EntityId) -> Test<Session<Desk>> {
        Ok(self.w.home.session(who)?)
    }

    /// The pages of every rendering that came back to `branch`, as the reader
    /// sees them.
    pub fn pages_on(&self, branch: BranchId) -> Test<Vec<u32>> {
        let session = self.session(self.w.people.reader)?;
        session.branches().switch(branch)?;
        rendered(&session)
    }

    pub fn open(&self, policy: StagingPolicy) -> Test<Vec<BranchId>> {
        let open = self.w.jobs.intakes().open_intakes(policy)?;
        Ok(open.into_iter().map(|(_, branch)| branch).collect())
    }

    /// The reviewer's approval of merging `intake` into `MAIN` as it would
    /// land before manual choices.
    pub fn approve(&self, intake: BranchId) -> Test<Approval> {
        let rev = self.session(self.rev)?;
        let review = self.w.jobs.intakes().preview_land(&rev, intake)?;
        Ok(rev.branches().approve(review.proposal()?)?)
    }

    /// Every grant reaching `who` on `branch`.
    pub fn grants_on(&self, who: EntityId, branch: BranchId) -> Test<usize> {
        let reaching = self.w.home.govern_read(|tx| tx.grants_reaching(who))?;
        let on = GrantTarget::Branch(branch);
        Ok(reaching.iter().filter(|g| g.target() == on).count())
    }

    pub fn status(&self, job: JobId) -> Test<worth_jobs::JobStatus> {
        Ok(self
            .w
            .jobs
            .status(&self.w.home.session(self.w.people.ana)?, job)?)
    }
}

pub(super) fn feature(s: &Staging) -> Test<BranchId> {
    s.grant_main(
        s.w.people.ana,
        "branch",
        &[Ability::Fork, Ability::Protect, Ability::Delete],
    )?;
    let ana = s.session(s.w.people.ana)?;
    Ok(worth_query_ops::OpsHome::new(&s.w.home).fork_feature(&ana, "feature")?)
}

pub(super) fn request<J: Asks>(
    s: &Staging,
    branch: BranchId,
    authority: JobAuthority,
) -> Test<JobId> {
    let ana = s.w.home.session(s.w.people.ana)?;
    ana.branches().switch(branch)?;
    let options = JobOptions {
        deadline: None,
        authority,
        timeout: LEASE,
        max_attempts: 3,
    };
    Ok(J::ask(&s.w.jobs, &ana, quoted(&ana, Quote::of(1))?, options)?.1)
}
