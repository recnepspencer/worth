//! The purchase desk with quarantined intake: an importer workload whose
//! results land only on intake branches, a reviewer who approves merges
//! into `MAIN` and a lead who lands or rejects them.
use std::sync::mpsc::{self, Receiver};

use worth_jobs::{
    enqueue, AdmissionMode, Error, JobAdmission, JobAuthority, JobDispatch, JobId, JobOptions,
    SignedJobLease, StagingPolicy, WorthJob,
};
use worth_query_decl::{Declares, Effect, EntityRef};
use worth_query_host::{
    Ability, Approval, BranchId, BranchProtection, EntityId, Grant, GrantTarget, HomeWorker,
    PurposeId, Rights, Run, Session, MAIN,
};
use worth_store::FaultPlan;

use super::world::{
    attach, Attach, Desk, RenderInput, RenderOutput, Rendering, Renderings, Request, StageAttach,
    Test, World, LEASE, SCOPE,
};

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
            const MAX_INPUT_BLOBS: usize = 1;
            const MAX_BLOB_CHUNK_BYTES: usize = 4 << 20;
            const DESTINATION: u64 = $destination;
            const OPERATION: u64 = 1;
            const PURPOSE: PurposeId = INTAKE_PURPOSE;
            const ADMISSION: AdmissionMode = AdmissionMode::StagingBranch($policy);
            type Input = RenderInput;
            type Output = RenderOutput;
            type Admit = StageAttach;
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
    let g = w.home.governance();
    let who = g.register_principal(name.as_bytes())?;
    let on_main = format!("{name}@main");
    let target = GrantTarget::Branch(MAIN);
    g.grant(&Grant::allow(
        g.grant_id(on_main.as_bytes()),
        who,
        Rights::of(main),
        target,
    ))?;
    let scope = GrantTarget::Scope(SCOPE);
    g.grant(&Grant::allow(
        g.grant_id(name.as_bytes()),
        who,
        Rights::of(rows),
        scope,
    ))?;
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

    fn on(w: World) -> Test<Self> {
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
        Ok(self.w.home.governance().protect(MAIN, protection)?)
    }

    /// Ana enqueues one job of kind `K` per quote, on `authority`; a
    /// worker serving `K` hands out their first leases.
    pub fn leases<K>(&self, quotes: &[u64], authority: JobAuthority) -> Test<Vec<SignedJobLease>>
    where
        K: WorthJob<Input = RenderInput>,
        Desk: Declares<Effect, JobDispatch<K>>,
    {
        self.attempted::<K>(quotes, authority, 3)
    }

    /// As [`Staging::leases`], each job given `max_attempts` attempts.
    pub fn attempted<K>(
        &self,
        quotes: &[u64],
        authority: JobAuthority,
        max_attempts: u32,
    ) -> Test<Vec<SignedJobLease>>
    where
        K: WorthJob<Input = RenderInput>,
        Desk: Declares<Effect, JobDispatch<K>>,
    {
        let w = &self.w;
        let options = JobOptions {
            authority,
            timeout: LEASE,
            max_attempts,
        };
        let session = w.home.session(w.people.ana)?;
        for &quote in quotes {
            let input = RenderInput { quote, template: 1 };
            session
                .try_act::<Request, _, Error>(Run::Fresh, w.people.ana, None, |d| {
                    enqueue::<K>(d, &input, options).map(drop)
                })?
                .executed()?;
        }
        let (mut worker, received) = self.worker::<K>()?;
        worker.drain_due()?;
        let leases: Vec<_> = received.try_iter().collect();
        if leases.len() != quotes.len() {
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
            .serve::<K>(self.w.home.worker(), move |leased| {
                sent.send(leased.lease).map_err(|_| Error::InvalidConfig)
            })?
            .build()?;
        Ok((worker, received))
    }

    /// The bot, holding only `Enter` and `Read` on `MAIN`, acting through
    /// Ana's delegation.
    pub fn quarantined_bot(&self) -> Test<JobAuthority> {
        let g = self.w.home.governance();
        let rights = Rights::of(&[Ability::Enter, Ability::Read]);
        let bot = self.w.people.bot;
        g.grant(&Grant::allow(
            g.grant_id(b"bot@main"),
            bot,
            rights,
            GrantTarget::Branch(MAIN),
        ))?;
        Ok(self.w.delegated())
    }

    /// Grants `who` `rights` on `MAIN` under `label`.
    pub fn grant_main(&self, who: EntityId, label: &str, rights: &[Ability]) -> Test {
        let g = self.w.home.governance();
        let main = GrantTarget::Branch(MAIN);
        g.grant(&Grant::allow(
            g.grant_id(label.as_bytes()),
            who,
            Rights::of(rights),
            main,
        ))?;
        Ok(())
    }

    /// The importer's leases of one `K` job per quote.
    pub fn imported<K>(&self, quotes: &[u64]) -> Test<Vec<SignedJobLease>>
    where
        K: WorthJob<Input = RenderInput>,
        Desk: Declares<Effect, JobDispatch<K>>,
    {
        self.leases::<K>(quotes, JobAuthority::Workload(self.importer))
    }

    /// Presents `lease`'s result of `pages`, attached as a new rendering.
    pub fn complete<K>(&self, lease: &SignedJobLease, pages: u32) -> Result<JobAdmission, Error>
    where
        K: WorthJob<Output = RenderOutput>,
        K::Admit:
            worth_query_decl::Writes<Rendering> + worth_query_decl::Writes<worth_jobs::JobRun>,
        Desk: Declares<Effect, JobDispatch<K>> + Declares<worth_query_decl::Action, K::Admit>,
    {
        let token = self.w.jobs.verify(lease)?;
        self.w
            .jobs
            .complete_job::<K>(token, &RenderOutput { pages }, |d, o, _| attach(d, o))
    }

    pub fn job(&self, lease: &SignedJobLease) -> Test<JobId> {
        Ok(self.w.jobs.verify(lease)?.job())
    }

    pub fn session(&self, who: EntityId) -> Test<Session<Desk>> {
        Ok(self.w.home.session(who)?)
    }

    /// The pages of every rendering `branch` holds, as the reader sees them.
    pub fn pages_on(&self, branch: BranchId) -> Test<Vec<u32>> {
        let session = self.session(self.w.people.reader)?;
        session.branches().switch(branch)?;
        let rows = session.pin()?.query(Renderings)?;
        let pages = rows.rows().iter().map(|row| Ok(row.decode()?.pages));
        pages
            .collect::<Result<_, worth_query_host::Error>>()
            .map_err(Into::into)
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
        Ok(rev.branches().approve(review.proposal())?)
    }

    /// Every grant reaching `who` on `branch`.
    pub fn grants_on(&self, who: EntityId, branch: BranchId) -> Test<usize> {
        let reaching = self.w.home.govern_read(|tx| tx.grants_reaching(who))?;
        let on = GrantTarget::Branch(branch);
        Ok(reaching.iter().filter(|g| g.target() == on).count())
    }

    /// Ana's rendering on `MAIN`, written directly.
    pub fn rendering(&self, pages: u32) -> Test<EntityRef<Rendering>> {
        let ana = self.w.people.ana;
        let session = self.session(ana)?;
        let acted = session.try_act::<Attach, _, Error>(Run::Fresh, ana, None, |d| {
            Ok(d.in_scope(SCOPE).insert(Rendering { pages })?)
        })?;
        Ok(acted.executed()?.0)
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
    Ok(s.w.home.fork_feature(&ana, "feature")?)
}

pub(super) fn request<J: WorthJob<Input = RenderInput>>(
    s: &Staging,
    branch: BranchId,
    authority: JobAuthority,
) -> Result<JobId, Error>
where
    Desk: Declares<Effect, JobDispatch<J>>,
{
    let ana = s.w.home.session(s.w.people.ana)?;
    ana.branches().switch(branch)?;
    let options = JobOptions {
        authority,
        timeout: LEASE,
        max_attempts: 3,
    };
    Ok(ana
        .try_act::<Request, _, Error>(Run::Fresh, ana.principal(), None, |d| {
            enqueue::<J>(
                d,
                &RenderInput {
                    quote: 1,
                    template: 1,
                },
                options,
            )
        })?
        .executed()?
        .0)
}
