//! A real home and jobs host rendering quotes outside it, a worker the
//! simulator drives, and the oracle's own record of every job, lease and
//! grant beside them. Some renderings are staged: their results wait on
//! intake branches until a reviewer approves and a lead lands them.

use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::Duration;

use worth_jobs::{
    enqueue, AdmissionMode, Error, JobAuthority, JobDispatch, JobHost, JobId, JobOptions, JobRun,
    SignedJobLease, StagingPolicy, WorthJob,
};
use worth_query_decl::{
    worth_program, BranchAuthorization, RebacPolicy, WorthAction, WorthBinaryValue, WorthQuery,
    WorthSchema,
};
use worth_query_host::{
    Ability, BranchId, BranchProtection, CursorKey, Draft, EntityId, Grant, GrantTarget, Home,
    HomeConfig, HomeId, HomeWorker, KmsScope, LocalKmsProvider, ManualClock, PurposeId, RamDisk,
    RamMedia, Rights, Run, ScopeKey, Timestamp, MAIN,
};
use worth_sso::HybridSigningKey;
use worth_value::{Clock, MasterKey, SecretBinding, SecretEnvelope};

use super::super::coverage::Coverage;

mod program;
pub use program::{
    attach, Attach, Custody, Desk, Job, Kind, Leased, Live, People, Render, RenderInput,
    RenderOutput, Renderings, Request, Staged, State, Who, FORK, HOME, INTAKE, LEASE, MAX_ATTEMPTS,
    MOST_JOBS, RETRY_CAP, SCOPE,
};

pub struct World {
    pub clock: Arc<ManualClock>,
    pub disk: RamDisk,
    pub custody: Custody,
    pub live: Option<Live>,
    pub people: People,
    /// The oracle: the home's recovery epochs so far, who is active, the
    /// delegated grant, every job and lease, and the renderings landed.
    pub epoch: u64,
    pub ana: bool,
    pub bot: bool,
    pub robot: bool,
    pub importer: bool,
    pub revoked: bool,
    pub lapses: Option<i64>,
    pub jobs: Vec<Job>,
    pub leases: Vec<Leased>,
    pub landed: usize,
    /// No pump since the clock last moved without one.
    pub stalled: bool,
    pub coverage: Coverage,
}

pub fn config(id: HomeId, clock: &Arc<ManualClock>) -> HomeConfig {
    HomeConfig::new(id, clock.clone(), CursorKey::new([7; 32]))
}

/// A jobs host on `home`, and a worker serving both kinds whose leases
/// arrive on the receiver.
pub fn serve(home: &Home<Desk>, signer: HybridSigningKey) -> Live {
    let jobs = JobHost::open(home.clone(), signer).expect("a jobs host");
    let (sent, received) = mpsc::channel();
    let staged = sent.clone();
    let worker = jobs
        .serve::<Render>(home.worker(), move |leased| {
            sent.send(leased.lease).map_err(|_| Error::InvalidConfig)
        })
        .expect("a served job");
    let worker = jobs
        .serve::<Staged>(worker, move |leased| {
            staged.send(leased.lease).map_err(|_| Error::InvalidConfig)
        })
        .expect("a served staged job")
        .on_error(|error| panic!("the worker failed: {error}"))
        .build()
        .expect("a worker");
    Live {
        home: home.clone(),
        jobs,
        worker,
        sent: received,
    }
}

impl World {
    pub fn create() -> Self {
        let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)));
        let disk = RamDisk::new();
        let (home, _) =
            Home::<Desk>::open(RamMedia::new(&disk), config(HOME, &clock)).expect("a home");
        let people = enroll(&home);
        let protection = BranchProtection::open().require_distinct_approver();
        home.governance()
            .protect(MAIN, protection)
            .expect("a protection");
        let custody = Custody::new();
        let live = serve(&home, custody.signer());
        Self {
            clock,
            disk,
            custody,
            live: Some(live),
            people,
            epoch: 1,
            ana: true,
            bot: true,
            robot: true,
            importer: true,
            revoked: false,
            lapses: None,
            jobs: Vec::new(),
            leases: Vec::new(),
            landed: 0,
            stalled: false,
            coverage: Coverage::default(),
        }
    }

    pub fn live(&mut self) -> &mut Live {
        self.live.as_mut().expect("a live home")
    }

    pub fn now(&self) -> i64 {
        self.clock.wall().expect("the clock").unix_micros()
    }

    /// Crashes the home and opens it again, at its next recovery epoch.
    pub fn crash(&mut self) {
        self.live = None;
        self.disk.crash();
        let (home, _) = Home::<Desk>::open(RamMedia::new(&self.disk), config(HOME, &self.clock))
            .expect("the home reopens");
        self.live = Some(serve(&home, self.custody.signer()));
        self.epoch += 1;
    }

    pub fn request(&mut self, kind: Kind) {
        self.request_on(kind, MAIN);
    }

    pub fn request_on(&mut self, kind: Kind, branch: BranchId) {
        let quote = self.jobs.len() as u64 + 1;
        let authority = match kind {
            Kind::Delegated => JobAuthority::Delegated {
                agent: self.people.bot,
                grant: self.live().home.governance().grant_id(b"bot<-ana"),
                target: GrantTarget::Scope(SCOPE),
            },
            Kind::Workload => JobAuthority::Workload(self.people.robot),
            Kind::Staged => JobAuthority::Workload(self.people.importer),
        };
        let options = JobOptions {
            authority,
            timeout: Duration::from_micros(LEASE.unsigned_abs()),
            max_attempts: MAX_ATTEMPTS,
        };
        let clerk = self.people.clerk;
        let session = self.live().home.session(clerk).expect("a session");
        session.branches().switch(branch).expect("origin");
        let acted = session.try_act::<Request, _, Error>(Run::Fresh, clerk, None, |d| {
            let input = RenderInput { quote };
            match kind {
                Kind::Staged => enqueue::<Staged>(d, &input, options),
                Kind::Workload | Kind::Delegated => enqueue::<Render>(d, &input, options),
            }
        });
        let id = acted.expect("an enqueue").executed().expect("committed").0;
        self.jobs.push(Job {
            id,
            kind,
            intake: None,
            closed: false,
            settled: None,
            holds: Vec::new(),
            state: State::Pending,
            progress: 0,
            attempt: 0,
            expires: 0,
            landed: None,
            fenced_by: None,
        });
    }

    /// Deactivates `who`, as the oracle records it.
    pub fn deactivate(&mut self, who: Who) {
        let principal = match who {
            Who::Robot => self.people.robot,
            Who::Bot => self.people.bot,
            Who::Ana => self.people.ana,
            Who::Importer => self.people.importer,
        };
        let g = self.live().home.governance();
        g.deactivate_principal(principal).expect("a deactivation");
        *match who {
            Who::Robot => &mut self.robot,
            Who::Bot => &mut self.bot,
            Who::Ana => &mut self.ana,
            Who::Importer => &mut self.importer,
        } = false;
    }

    /// Whether `job`'s authority stands on the home clock now.
    pub fn stands(&self, job: &Job) -> bool {
        self.stands_at(job, self.now())
    }

    /// Every agent in this world has its own origin entry grant.
    pub fn can_enter(&self, job: &Job) -> bool {
        match job.kind {
            Kind::Workload => self.robot,
            Kind::Staged => self.importer,
            Kind::Delegated => self.bot,
        }
    }

    /// A pump may advance across a delegation deadline after dispatch.
    pub fn stands_at(&self, job: &Job, issued: i64) -> bool {
        let live = self.lapses.is_none_or(|at| issued < at);
        self.can_enter(job) && (job.kind != Kind::Delegated || (self.ana && !self.revoked && live))
    }

    /// Delegates the scope's rows to the bot again, until `until`.
    pub fn regrant(&mut self, until: Option<i64>) {
        let (bot, rows) = (
            self.people.bot,
            Rights::of(&[Ability::Read, Ability::Write]),
        );
        let g = self.live().home.governance();
        let grant = Grant::allow(
            g.grant_id(b"bot<-ana"),
            bot,
            rows,
            GrantTarget::Scope(SCOPE),
        )
        .delegated_from(g.grant_id(b"ana"));
        let grant = match until {
            Some(at) => grant.expiring_at(Timestamp::from_unix_micros(at)),
            None => grant,
        };
        g.grant(&grant).expect("a delegation");
        self.lapses = until;
    }

    pub fn renderings(&mut self) -> usize {
        self.renderings_on(MAIN).len()
    }

    /// The pages of every rendering `branch` holds, as the reader reads.
    pub fn renderings_on(&mut self, branch: BranchId) -> Vec<u32> {
        let reader = self.people.reader;
        let session = self.live().home.session(reader).expect("a session");
        session.branches().switch(branch).expect("the branch");
        let page = session
            .pin()
            .expect("a pin")
            .query(Renderings)
            .expect("rows");
        let rows = page.rows().iter();
        rows.map(|row| row.decode().expect("a rendering").pages)
            .collect()
    }

    /// The intakes a staged job's result waits on, as the oracle holds them.
    pub fn intakes(&self) -> Vec<BranchId> {
        let open = self.jobs.iter().filter(|j| !j.closed);
        let mut open: Vec<_> = open.filter_map(|j| j.intake).collect();
        open.sort();
        open
    }
}

pub(super) fn enroll(home: &Home<Desk>) -> People {
    let g = home.governance();
    let branch = Rights::of(&[
        Ability::Enter,
        Ability::Commit,
        Ability::Read,
        Ability::Write,
    ]);
    let rows = Rights::of(&[Ability::Read, Ability::Write]);
    let mut who = Vec::new();
    for name in ["clerk", "ana", "bot", "robot", "reader"] {
        let principal = g.register_principal(name.as_bytes()).expect("a principal");
        let main = format!("{name}@main");
        g.grant(&Grant::allow(
            g.grant_id(main.as_bytes()),
            principal,
            branch,
            GrantTarget::Branch(MAIN),
        ))
        .expect("a branch grant");
        who.push(principal);
    }
    let scope = GrantTarget::Scope(SCOPE);
    let [clerk, ana, bot, robot, reader] = who[..] else {
        panic!("five principals");
    };
    // The importer only enters and reads `MAIN`, the reviewer also
    // approves merges into it and the lead merges and deletes; none of
    // them writes it.
    let (enter, read) = (Ability::Enter, Ability::Read);
    let staff = [
        ("importer", Rights::of(&[enter, read])),
        ("rev", Rights::of(&[enter, read, Ability::Approve])),
        (
            "lead",
            Rights::of(&[enter, read, Ability::Merge, Ability::Delete]),
        ),
    ];
    let staff = staff.map(|(name, on_main)| {
        let principal = g.register_principal(name.as_bytes()).expect("a principal");
        let main = format!("{name}@main");
        let target = GrantTarget::Branch(MAIN);
        g.grant(&Grant::allow(
            g.grant_id(main.as_bytes()),
            principal,
            on_main,
            target,
        ))
        .expect("a branch grant");
        g.grant(&Grant::allow(
            g.grant_id(name.as_bytes()),
            principal,
            rows,
            scope,
        ))
        .expect("a grant");
        principal
    });
    let [importer, rev, lead] = staff;
    g.grant(&Grant::allow(g.grant_id(b"ana"), ana, rows, scope).delegable())
        .expect("a grant");
    g.grant(&Grant::allow(g.grant_id(b"robot"), robot, rows, scope))
        .expect("a grant");
    // The bot's own rights on the scope: a job it runs on Ana's
    // delegation still stands or falls with that delegation alone.
    g.grant(&Grant::allow(g.grant_id(b"bot"), bot, rows, scope))
        .expect("a grant");
    let reads = Rights::of(&[Ability::Read]);
    g.grant(&Grant::allow(g.grant_id(b"reader"), reader, reads, scope))
        .expect("a grant");
    g.grant(
        &Grant::allow(g.grant_id(b"bot<-ana"), bot, rows, scope).delegated_from(g.grant_id(b"ana")),
    )
    .expect("a delegation");
    People {
        clerk,
        ana,
        bot,
        robot,
        reader,
        importer,
        rev,
        lead,
    }
}
