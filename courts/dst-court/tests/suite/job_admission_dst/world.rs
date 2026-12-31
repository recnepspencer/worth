//! A real home and jobs host rendering quotes outside it, a worker the
//! simulator drives, and the oracle's own record of every job, lease and
//! grant beside them. Some renderings are staged: their results wait on
//! intake branches until a reviewer approves and a lead lands them.

use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::Duration;

use worth_jobs::{
    AdmissionMode, Error, JobAuthority, JobDispatch, JobHost, JobId, JobOptions, JobRun,
    SignedJobLease, StagingPolicy, WorthJob,
};
use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, BranchProtection, EntityId, EntityRef,
    EvidenceRef, PurposeId, RebacPolicy, Rights, ScopeKey, Timestamp, WorthAction, WorthEntity,
    WorthQuery,
};
use worth_query_host::{
    BranchId, Confined, Grant, GrantTarget, Home, HomeId, KmsScope, Run, SnapshotRead, Standing,
    MAIN,
};
use worth_query_open::{
    CursorKey, HomeBuilder, HomeConfig, LocalKmsProvider, ManualClock, RamDisk, RamMedia,
};
use worth_query_ops::HomeWorker;
use worth_sso::HybridSigningKey;
use worth_value::{Clock, MasterKey, SecretBinding, SecretEnvelope};

use super::super::coverage::Coverage;

mod program;
pub use program::{
    desk, Custody, Desk, Edit, Job, Kind, Leased, Live, People, Quote, Render, Rendering,
    Renderings, Request, Staged, State, Who, FORK, HOME, INTAKE, LEASE, MAX_ATTEMPTS, MOST_JOBS,
    RETRY_CAP, SCOPE,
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
    HomeConfig::new(id, clock.clone(), CursorKey::new([7; 32])).birth_key(crate::suite::birth_key())
}

/// A jobs host on `home`, and a worker serving both kinds whose leases
/// arrive on the receiver.
pub fn serve(home: &Home<Desk>, signer: HybridSigningKey) -> Live {
    let jobs = JobHost::open(home.clone(), signer).expect("a jobs host");
    let (sent, received) = mpsc::channel();
    let staged = sent.clone();
    let worker = jobs
        .serve::<Render>(
            worth_query_ops::HomeWorkerBuilder::new(home),
            move |leased| sent.send(leased.lease).map_err(|_| Error::InvalidConfig),
        )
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
        let (home, _) = desk(RamMedia::new(&disk), config(HOME, &clock))
            .open()
            .expect("a home");
        let people = enroll(&home);
        let protection = BranchProtection::open().require_distinct_approver();
        worth_query_ops::OpsHome::new(&home)
            .governance()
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
        let (home, _) = desk(RamMedia::new(&self.disk), config(HOME, &self.clock))
            .open()
            .expect("the home reopens");
        self.live = Some(serve(&home, self.custody.signer()));
        self.epoch += 1;
    }

    pub fn request(&mut self, kind: Kind) {
        self.request_on(kind, MAIN);
    }

    pub fn request_on(&mut self, kind: Kind, branch: BranchId) {
        let number = self.jobs.len() as u64 + 1;
        let authority = match kind {
            Kind::Delegated => JobAuthority::Delegated {
                agent: self.people.bot,
                grant: worth_query_host::grant_named(b"bot<-ana"),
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
        let quoted = session.act(Run::fresh(clerk, Edit {}), |d, _| {
            d.in_scope(SCOPE).insert(Quote { number })
        });
        let quote = quoted.expect("a quote").executed().expect("committed").0;
        let acted = session.try_act::<_, _, Error>(Run::fresh(quote, Request {}), |d, _| {
            let asked = d.request_answer::<Rendering>(quote)?;
            match kind {
                Kind::Staged => self.live().jobs.dispatch::<Staged>(d, &asked, options),
                Kind::Workload | Kind::Delegated => {
                    self.live().jobs.dispatch::<Render>(d, &asked, options)
                }
            }
        });
        let id = acted.expect("a dispatch").executed().expect("committed").0;
        self.jobs.push(Job {
            id,
            kind,
            quote,
            origin: branch,
            edited: false,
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

    /// Edits what job `i` was asked about, and `back` to what it said.
    pub fn edit(&mut self, i: usize, back: bool) {
        let (quote, origin, number) = (self.jobs[i].quote, self.jobs[i].origin, i as u64 + 1);
        let clerk = self.people.clerk;
        let session = self.live().home.session(clerk).expect("a session");
        session.branches().switch(origin).expect("origin");
        let there = number + 100;
        for number in [there, if back { number } else { there + 1 }] {
            let edited = session.act(Run::fresh(quote, Edit {}), |d, _| {
                d.set(quote, Quote::NUMBER, number)
            });
            edited.expect("an edit").executed().expect("committed");
        }
        self.jobs[i].edited = true;
    }

    /// Deactivates `who`, as the oracle records it.
    pub fn deactivate(&mut self, who: Who) {
        let principal = match who {
            Who::Robot => self.people.robot,
            Who::Bot => self.people.bot,
            Who::Ana => self.people.ana,
            Who::Importer => self.people.importer,
        };
        let g = worth_query_ops::OpsHome::new(&self.live().home).governance();
        g.deactivate_principal(principal).expect("a deactivation");
        *match who {
            Who::Robot => &mut self.robot,
            Who::Bot => &mut self.bot,
            Who::Ana => &mut self.ana,
            Who::Importer => &mut self.importer,
        } = false;
    }

    /// Whether `job`'s question and authority stand on the home clock now.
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
        !job.edited
            && self.can_enter(job)
            && (job.kind != Kind::Delegated || (self.ana && !self.revoked && live))
    }

    /// Delegates the scope's rows to the bot again, until `until`.
    pub fn regrant(&mut self, until: Option<i64>) {
        let (bot, rows) = (
            self.people.bot,
            Rights::of(&[Ability::Read, Ability::Write]),
        );
        let grant = Grant::allow(
            worth_query_host::grant_named(b"bot<-ana"),
            bot,
            rows,
            GrantTarget::Scope(SCOPE),
        )
        .delegated_from(worth_query_host::grant_named(b"ana"));
        let grant = match until {
            Some(at) => grant.expiring_at(Timestamp::from_unix_micros(at)),
            None => grant,
        };
        self.live()
            .home
            .govern(|tx| tx.grant(&grant))
            .map(|_| ())
            .expect("a delegation");
        self.lapses = until;
    }

    pub fn renderings(&mut self) -> usize {
        self.renderings_on(MAIN).len()
    }

    /// The pages of every rendering that came back to `branch`, whether or
    /// not its quote was edited since, as the reader reads them.
    pub fn renderings_on(&mut self, branch: BranchId) -> Vec<u32> {
        let reader = self.people.reader;
        let session = self.live().home.session(reader).expect("a session");
        session.branches().switch(branch).expect("the branch");
        let pin = session.pin().expect("a pin");
        let rows = pin
            .query_with(Renderings, worth_query_host::QueryOptions::All)
            .expect("rows")
            .into_rows();
        let landed = rows.iter().filter_map(|row| {
            let row = row.id().expect("a rendering");
            match pin.standing(row).expect("its standing").expect("a row") {
                Standing::Current { value, .. } => Some(value),
                Standing::Retired { historical, .. } => historical,
                Standing::Open | Standing::Expired { .. } => None,
            }
        });
        let mut landed: Vec<u32> = landed.collect();
        landed.sort_unstable();
        landed
    }

    /// The intakes a staged job's result waits on, as the oracle holds them.
    pub fn intakes(&self) -> Vec<BranchId> {
        let open = self.jobs.iter().filter(|j| !j.closed);
        let mut open: Vec<_> = open.filter_map(|j| j.intake).collect();
        open.sort();
        open
    }
}

mod enrollment;
pub(super) use enrollment::enroll;
