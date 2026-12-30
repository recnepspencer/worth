//! A purchase desk whose quotes are rendered outside the home: a user
//! requests a rendering, a worker renders it, and its page count lands as
//! a `Rendering` row through the fenced admission.
use std::error::Error as StdError;
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::Duration;

use worth_jobs::{
    enqueue, AdmissionMode, Error, JobAuthority, JobDispatch, JobHost, JobId, JobOptions, JobRun,
    LeasedJob, WorthJob,
};
use worth_query_decl::{
    worth_program, BranchAuthorization, RebacPolicy, WorthAction, WorthBinaryValue, WorthQuery,
    WorthSchema,
};
use worth_query_host::{
    Ability, CursorKey, Draft, EntityId, Grant, GrantTarget, Home, HomeConfig, HomeId, HomeWorker,
    KmsScope, LocalKmsProvider, ManualClock, PurposeId, RamDisk, RamMedia, Rights, Run, ScopeKey,
    Timestamp, MAIN,
};
use worth_sso::HybridSigningKey;
use worth_value::{MasterKey, SecretBinding, SecretEnvelope};

use super::lifecycle::Proof;
use super::output_families::{Field, Fields, ImportField, Solve, Tile, Tiles};
use super::staging_world::{Extract, Import, Single};

pub type Test<T = ()> = Result<T, Box<dyn StdError>>;

/// Worker failures across the suite: every test expects none.
static FAILURES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub const HOME: HomeId = HomeId::from_bytes([42; 16]);
pub const SCOPE: ScopeKey = ScopeKey::__from_raw_storage(3);
pub const RENDER_PURPOSE: PurposeId = PurposeId::new(7);
pub const LEASE: Duration = Duration::from_secs(60);

#[derive(WorthSchema)]
#[worth(entity = "desk.rendering")]
pub struct Rendering {
    pub pages: u32,
}

#[derive(WorthQuery)]
#[worth(query = "desk.renderings", from = Rendering, ability = Read, order_by(pages))]
pub struct Renderings;

/// Requests a rendering: enqueues the job in its own commit.
#[derive(WorthAction)]
#[worth(action = "desk.request", writes(JobRun), effect = external)]
pub struct Request {}

/// Attaches a rendered quote: the job's admission.
#[derive(WorthAction)]
#[worth(
    action = "desk.attach",
    writes(
        Rendering, Artifact, Restricted, Worker, Published, Field, Tile, JobRun
    )
)]
pub struct Attach {}

#[derive(WorthAction)]
#[worth(
    action = "desk.attach_staged", basis = reviewed,
    writes(Rendering, Artifact, Field, Tile, JobRun)
)]
pub struct StageAttach {}

use super::attempt_custody::{Published, Worker};
use super::input_blobs::Restricted;
use super::worker_control::{Archive, Artifact, Export};
worth_program! {
    pub struct Desk;
    name: "desk",
    version: 1,
    entities: [Rendering,Artifact,Restricted,Worker,Published,Field,Tile],
    records: [JobRun],
    queries: [Renderings,Fields,Tiles],
    actions: [Request, Attach, StageAttach],
    effects: [
        JobDispatch<Solve>, JobDispatch<ImportField>, JobDispatch<Archive>, JobDispatch<Render>, JobDispatch<Export>,JobDispatch<Proof>,
        JobDispatch<Extract>, JobDispatch<Import>, JobDispatch<Single>,
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(namespace = "desk.render_input")]
pub struct RenderInput {
    pub quote: u64,
    pub template: u32,
}

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(namespace = "desk.render_output")]
pub struct RenderOutput {
    pub pages: u32,
}

pub struct Render;

impl WorthJob for Render {
    const MAX_INPUT_BLOBS: usize = 2;
    const MAX_INPUT_BLOB_BYTES: u64 = 100_000;
    const MAX_INPUT_BYTES: u64 = 120_000;
    const MAX_DOWNLOAD_CHUNK_BYTES: usize = 65_537;
    const MAX_BLOB_CHUNK_BYTES: usize = 4 << 20;
    const DESTINATION: u64 = 0x5044_4601;
    const OPERATION: u64 = 1;
    const PURPOSE: PurposeId = RENDER_PURPOSE;
    const ADMISSION: AdmissionMode = AdmissionMode::Direct;
    type Input = RenderInput;
    type Output = RenderOutput;
    type Admit = Attach;

    fn admit_answer(
        _: &Self::Input,
        value: &Self::Output,
        _: &worth_jobs::JobBlobs,
        work: &worth_query_host::Work,
    ) -> Result<(), Error> {
        // Even a validator that swallows the stop cannot publish.
        let _ignored = work.charge(u64::from(value.pages), worth_query_host::ChargedBytes::ZERO);
        Ok(())
    }
}

/// The admission of a rendering: one `Rendering` row in the desk's scope.
pub fn attach<A: worth_query_decl::Writes<Rendering>>(
    d: &mut Draft<'_, Desk, A>,
    output: &RenderOutput,
) -> Result<(), Error> {
    d.in_scope(SCOPE).insert(Rendering {
        pages: output.pages,
    })?;
    Ok(())
}

/// The principals of the desk.
#[derive(Clone, Copy, Debug)]
pub struct People {
    /// A user who delegates to `bot` and may request renderings.
    pub ana: EntityId,
    /// An agent acting only through Ana's delegation on the scope.
    pub bot: EntityId,
    /// A workload acting on its own grants.
    pub robot: EntityId,
    /// Reads the desk's rows and nothing more.
    pub reader: EntityId,
}

/// Where the lease signing key's seeds are sealed.
pub struct Custody {
    pub kms: LocalKmsProvider,
    pub scope: KmsScope,
    pub sealed: SecretEnvelope,
}

fn binding(scope: &KmsScope) -> SecretBinding<'_> {
    SecretBinding {
        home: HOME,
        entity: EntityId::from_le_bytes([0; 16]),
        aspect: "desk.lease_key",
        field: "seeds",
        scope,
    }
}

impl Custody {
    pub fn new() -> Test<Self> {
        let kms = LocalKmsProvider::from_master_key(MasterKey::hybrid([9; 32]));
        let scope = KmsScope::new("desk.jobs")?;
        let (_, sealed) = HybridSigningKey::create(&kms, binding(&scope))?;
        Ok(Self { kms, scope, sealed })
    }

    pub fn signer(&self) -> Test<HybridSigningKey> {
        Ok(HybridSigningKey::open(
            &self.kms,
            binding(&self.scope),
            &self.sealed,
        )?)
    }
}

pub struct World {
    pub clock: Arc<ManualClock>,
    pub disk: RamDisk,
    pub custody: Custody,
    pub home: Home<Desk>,
    pub jobs: JobHost<Desk>,
    pub people: People,
}

pub fn config(id: HomeId, clock: &Arc<ManualClock>) -> HomeConfig {
    HomeConfig::new(id, clock.clone(), CursorKey::new([7; 32]))
}

impl World {
    pub fn new() -> Test<Self> {
        Self::crashing(worth_store::FaultPlan::none())
    }

    /// A world whose storage crashes where `plan` says.
    pub fn crashing(plan: worth_store::FaultPlan) -> Test<Self> {
        let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)));
        let disk = RamDisk::new();
        let media = RamMedia::with_faults(&disk, plan);
        let (home, _) = Home::<Desk>::open(media, config(HOME, &clock))?;
        let custody = Custody::new()?;
        let people = enroll(&home)?;
        let jobs = JobHost::open(home.clone(), custody.signer()?)?;
        Ok(Self {
            clock,
            disk,
            custody,
            home,
            jobs,
            people,
        })
    }

    /// Crashes the home and opens it again, with a new recovery epoch.
    pub fn crash_and_reopen(self) -> Test<Self> {
        let Self {
            clock,
            disk,
            custody,
            home,
            jobs,
            people,
        } = self;
        drop(jobs);
        drop(home);
        disk.crash();
        let (home, _) = Home::<Desk>::open(RamMedia::new(&disk), config(HOME, &clock))?;
        let jobs = JobHost::open(home.clone(), custody.signer()?)?;
        Ok(Self {
            clock,
            disk,
            custody,
            home,
            jobs,
            people,
        })
    }

    pub fn advance(&self, by: Duration) -> Test {
        Ok(self.clock.advance(by)?)
    }

    /// Ana enqueues a rendering of `quote` on `authority`.
    pub fn request(&self, quote: u64, authority: JobAuthority) -> Result<JobId, Error> {
        let options = JobOptions {
            authority,
            timeout: LEASE,
            max_attempts: 3,
        };
        let input = RenderInput { quote, template: 1 };
        self.request_with(&input, options)
    }

    pub fn request_with(&self, input: &RenderInput, options: JobOptions) -> Result<JobId, Error> {
        let session = self.home.session(self.people.ana)?;
        let acted =
            session.try_act::<Request, _, Error>(Run::Fresh, self.people.ana, None, |d| {
                enqueue::<Render>(d, input, options)
            })?;
        Ok(acted.executed()?.0)
    }

    pub fn workload(&self) -> JobAuthority {
        JobAuthority::Workload(self.people.robot)
    }

    pub fn delegated(&self) -> JobAuthority {
        JobAuthority::Delegated {
            agent: self.people.bot,
            grant: self.home.governance().grant_id(b"bot<-ana"),
            target: GrantTarget::Scope(SCOPE),
        }
    }

    /// A manual worker serving renderings, and where its leases arrive.
    pub fn worker(&self) -> Test<(HomeWorker<'static, Desk>, Receiver<LeasedJob<Render>>)> {
        let (sent, leases) = mpsc::channel();
        let worker = self
            .jobs
            .serve::<Render>(self.home.worker(), move |leased| {
                sent.send(leased).map_err(|_| Error::InvalidConfig)
            })?
            .on_error(|error| {
                use std::io::Write;
                let _written = writeln!(std::io::stderr(), "worker failed: {error}");
                FAILURES.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            })
            .build()?;
        Ok((worker, leases))
    }

    /// Stop on the first reissue, even if a prompt probe would also
    /// expire the second lease within the original wait bound.
    pub fn pump_to_retry(
        &self,
        worker: &mut HomeWorker<'static, Desk>,
        job: JobId,
        span: Duration,
    ) -> Test {
        let viewer = self.home.session(self.people.ana)?;
        self.pump_until(worker, span, || {
            matches!(
                self.jobs.status(&viewer, job),
                Ok(worth_jobs::JobStatus::Running { attempt: 2, .. })
            )
        })
        .map(drop)
    }

    /// Runs `worker` through every wake within `span` of now, moving the
    /// clock to each in turn and ending at `span`.
    pub fn pump(&self, worker: &mut HomeWorker<'static, Desk>, span: Duration) -> Test {
        self.pump_until(worker, span, || false).map(|_| ())
    }

    /// As [`World::pump`], but stops at the first wake after which `done`
    /// holds, and answers whether it did.
    pub fn pump_until(
        &self,
        worker: &mut HomeWorker<'static, Desk>,
        span: Duration,
        mut done: impl FnMut() -> bool,
    ) -> Test<bool> {
        let end = self.now()?.saturating_add(Timestamp::whole_micros(span)?);
        loop {
            worker.drain_due()?;
            if FAILURES.load(std::sync::atomic::Ordering::SeqCst) != 0 {
                return Err("a worker failed".into());
            }
            if done() {
                return Ok(true);
            }
            let next = worker
                .next_wake()
                .map(|at| at.get())
                .unwrap_or(end)
                .min(end);
            let now = self.now()?;
            if next > now {
                self.clock.advance(Duration::from_micros(next - now))?;
                worker.wake();
            } else if now >= end {
                return Ok(false);
            }
        }
    }

    pub fn now(&self) -> Test<u64> {
        Ok(u64::try_from(self.home.clock()?.unix_micros())?)
    }

    /// How many renderings `MAIN` holds.
    pub fn renderings(&self) -> Test<usize> {
        let session = self.home.session(self.people.reader)?;
        Ok(session.pin()?.query(Renderings)?.rows().len())
    }
}

/// Ana and the robot hold rights on the scope's rows; the bot holds them
/// only through Ana's delegable grant. Each also holds `MAIN` itself, to
/// enter it, commit to it and keep job records there.
pub(super) fn enroll(home: &Home<Desk>) -> Test<People> {
    let g = home.governance();
    let branch = Rights::of(&[
        Ability::Enter,
        Ability::Commit,
        Ability::Read,
        Ability::Write,
    ]);
    let rows = Rights::of(&[Ability::Read, Ability::Write]);
    let mut enrolled = Vec::new();
    for name in ["ana", "bot", "robot", "reader"] {
        let who = g.register_principal(name.as_bytes())?;
        let main = format!("{name}@main");
        g.grant(&Grant::allow(
            g.grant_id(main.as_bytes()),
            who,
            branch,
            GrantTarget::Branch(MAIN),
        ))?;
        enrolled.push(who);
    }
    let [ana, bot, robot, reader] = enrolled[..] else {
        return Err("four principals".into());
    };
    let scope = GrantTarget::Scope(SCOPE);
    g.grant(&Grant::allow(g.grant_id(b"ana"), ana, rows, scope).delegable())?;
    g.grant(&Grant::allow(g.grant_id(b"robot"), robot, rows, scope))?;
    let reads = Rights::of(&[Ability::Read]);
    g.grant(&Grant::allow(g.grant_id(b"reader"), reader, reads, scope))?;
    g.grant(
        &Grant::allow(g.grant_id(b"bot<-ana"), bot, rows, scope).delegated_from(g.grant_id(b"ana")),
    )?;
    Ok(People {
        ana,
        bot,
        robot,
        reader,
    })
}
