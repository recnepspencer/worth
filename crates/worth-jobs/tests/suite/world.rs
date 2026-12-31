//! A purchase desk whose quotes are rendered outside the home: a user asks
//! what a quote needs rendered, a worker renders it, and its page count lands
//! as the value of that very question through the fenced admission.
use std::error::Error as StdError;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use worth_jobs::{
    AdmissionMode, Error, JobAuthority, JobDispatch, JobHost, JobId, JobOptions, JobRun, LeasedJob,
    WorthJob,
};
use worth_query_decl::{
    worth_program, Ability, BlobField, BranchAuthorization, Declares, EntityId, EntityRef,
    EvidenceRef, ProducerRefusal, PurposeId, RebacPolicy, Rights, ScopeKey, Timestamp, WorthAction,
    WorthBinaryValue, WorthProducer, WorthQuery, WorthSchema,
};
use worth_query_host::{
    AnswerRejection, ChargedBytes, Confined, CursorKey, Grant, GrantTarget, Home, HomeBuilder,
    HomeConfig, HomeId, HomeWorker, KmsScope, LocalKmsProvider, ManualClock, RamDisk, RamMedia,
    Run, Session, SnapshotRead, Standing, MAIN,
};
use worth_sso::HybridSigningKey;
use worth_value::{MasterKey, SecretBinding, SecretEnvelope};

use super::attempt_custody::Worker;
use super::input_blobs::Restricted;
use super::lifecycle::Proof;
use super::output_families::{
    tiled, Field, Fields, Grid, ImportField, Solve, Tile, Tiles, Unlimited,
};
use super::staging_world::{Extract, Import, Single};
use super::worker_control::{Archive, Artifact, Export, Scan};

pub type Test<T = ()> = Result<T, Box<dyn StdError>>;

/// Worker failures across the suite: every test expects none.
static FAILURES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub const HOME: HomeId = HomeId::from_bytes([42; 16]);
pub const SCOPE: ScopeKey = ScopeKey::__from_raw_storage(3);
pub const RENDER_PURPOSE: PurposeId = PurposeId::new(7);
pub const LEASE: Duration = Duration::from_secs(60);

/// What a file of the desk holds.
#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(namespace = "desk.sheet")]
pub struct Sheet {
    pub pages: u32,
}

/// The tiles a solver is asked for.
#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(namespace = "desk.wanted")]
pub struct Wanted {
    pub tiles: Vec<u64>,
}

impl From<Vec<u64>> for Wanted {
    fn from(tiles: Vec<u64>) -> Self {
        Self { tiles }
    }
}

/// A quote, with the files a worker needs to answer questions about it.
#[derive(WorthSchema)]
#[worth(entity = "desk.quote")]
pub struct Quote {
    pub number: u64,
    pub wanted: Wanted,
    #[worth(valid_until)]
    pub until: Option<Timestamp>,
    #[worth(weak_ref = "a file the quote may name")]
    pub first: Option<EntityRef<Artifact>>,
    #[worth(weak_ref = "a file the quote may name")]
    pub second: Option<EntityRef<Artifact>>,
    #[worth(weak_ref = "a file the quote may name")]
    pub sealed: Option<EntityRef<Restricted>>,
}

/// What a renderer is told: the quote's number and its files.
#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(namespace = "desk.brief")]
pub struct Brief {
    pub quote: u64,
    pub files: Vec<BlobField<Sheet>>,
}

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(namespace = "desk.render_refusal")]
pub enum Refused {
    #[worth(say = "quote {quote} was rendered as no pages")]
    Blank { quote: u64 },
}

#[derive(WorthProducer)]
#[worth(producer = "desk.briefing", question = EntityRef<Quote>, evaluation = fresh, output = Brief, refusal = Refused,
        reads(Quote::{NUMBER, FIRST, SECOND, SEALED}, Artifact::DATA, Restricted::DATA),
        memo(Quote::NUMBER, Quote::FIRST, Quote::SECOND, Quote::SEALED, Artifact::DATA,
        Restricted::DATA))]
pub struct Briefing;

/// The files `quote` names, in order.
pub(super) fn files<P, W>(
    r: &Confined<'_, P, W>,
    quote: EntityRef<Quote>,
) -> Result<Vec<BlobField<Sheet>>, worth_query_host::Error>
where
    P: Declares<worth_query_decl::Entity, Quote>
        + Declares<worth_query_decl::Entity, Artifact>
        + Declares<worth_query_decl::Entity, Restricted>,
{
    let mut files = Vec::new();
    for name in [
        r.field(quote, Quote::FIRST)?,
        r.field(quote, Quote::SECOND)?,
    ] {
        if let Some(file) = name.present().flatten() {
            files.extend(r.field(file, Artifact::DATA)?.present().flatten());
        }
    }
    if let Some(file) = r.field(quote, Quote::SEALED)?.present().flatten() {
        files.extend(r.field(file, Restricted::DATA)?.present().flatten());
    }
    Ok(files)
}

impl Briefing {
    fn evaluate<P>(
        r: &Confined<'_, P, Self>,
        quote: &EntityRef<Quote>,
    ) -> Result<Brief, worth_query_host::Demanded<<Self as worth_query_decl::WorthProducer>::Refusal>>
    where
        P: worth_query_decl::Declares<worth_query_decl::Entity, Quote>
            + worth_query_decl::Declares<worth_query_decl::Entity, Artifact>
            + worth_query_decl::Declares<worth_query_decl::Entity, Restricted>,
    {
        let quote = *quote;
        let number = r.field(quote, Quote::NUMBER)?.present();
        Ok(Brief {
            quote: number.ok_or(worth_query_host::Error::NotFound(quote.id()))?,
            files: files(r, quote)?,
        })
    }
}

/// A rendering someone asked for, and its page count once it came back.
#[derive(WorthSchema)]
#[worth(entity = "desk.rendering", answers = Briefing)]
pub struct Rendering {
    pub quote: EntityRef<Quote>,
    #[worth(evidence)]
    pub asked: EvidenceRef<Briefing>,
    #[worth(answer = job)]
    pub pages: Option<u32>,
}

#[derive(WorthQuery)]
#[worth(query = "desk.renderings", from = Rendering, ability = Read, order_by(quote))]
pub struct Renderings;

/// Asks for a job's answer and dispatches it in the same commit.
#[derive(WorthAction)]
#[worth(
    action = "desk.request",
    writes(Rendering, Field, Scan, JobRun),
    effect = external
)]
pub struct Request {}

/// Edits the desk's own rows.
#[derive(WorthAction)]
#[worth(
    action = "desk.edit",
    writes(Quote, Artifact, Restricted, Worker, Tile)
)]
pub struct Edit {}

worth_program! {
    pub struct Desk;
    name: "desk",
    version: 1,
    entities: [Quote,Rendering,Scan,Artifact,Restricted,Worker,Field,Tile],
    records: [JobRun],
    queries: [Renderings,Fields,Tiles],
    actions: [Request, Edit, Print],
    policies: [super::staging_races::Conditional, super::staging_races::OptionalVote, super::staging_races::Reviewed],
    producers: [Briefing, Grid],
    effects: [
        JobDispatch<Solve>, JobDispatch<ImportField>, JobDispatch<Archive>, JobDispatch<Render>, JobDispatch<Export>,JobDispatch<Proof>,
        JobDispatch<Extract>, JobDispatch<Import>, JobDispatch<Single>, JobDispatch<Unlimited>,
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[derive(WorthSchema)]
#[worth(entity = "desk.print_case")]
pub struct PrintCase {
    rendering: worth_query_decl::AnswerRef<Rendering>,
}

#[derive(WorthProducer)]
#[worth(producer = "desk.print_case_of", evaluation = fresh, required, reads(Rendering::QUOTE), case = PrintCase)]
pub struct PrintCaseOf;

const REVIEW: worth_query_decl::QuorumExpr = worth_query_decl::QuorumExpr::AtLeast {
    count: std::num::NonZeroU8::MIN,
    ability: Ability::Approve,
    distinct_from_authors: true,
};

#[derive(WorthAction)]
#[worth(action = "desk.print", writes(Quote::WANTED), quorum = REVIEW, approves = PrintCaseOf)]
pub struct Print {
    pub rendering: EntityRef<Rendering>,
}

pub struct Render;

impl WorthJob for Render {
    const DESTINATION: u64 = 0x5044_4601;
    const OPERATION: u64 = 1;
    const PURPOSE: PurposeId = RENDER_PURPOSE;
    const ADMISSION: AdmissionMode = AdmissionMode::Direct;
    type Answer = Rendering;
}

/// Where a test may hold the home's next check of an answer: inside the
/// attempt's draft, after it opened the question and before it seals.
#[derive(Clone, Default)]
pub struct Hold(Arc<Mutex<Option<(Sender<()>, Receiver<()>)>>>);

impl Hold {
    /// Tells the holder the check was reached and waits to be let go.
    pub fn pass(&self) {
        let held = self.0.lock().ok().and_then(|mut held| held.take());
        if let Some((reached, go)) = held {
            let _told = reached.send(());
            // Let go by a message, or by the holder giving up.
            let _go = go.recv();
        }
    }

    /// Runs `race` while the first check inside `attempt` is held, then lets
    /// `attempt` finish. Fails when no check was reached.
    pub fn racing<T: Send>(
        &self,
        attempt: impl FnOnce() -> T + Send,
        race: impl FnOnce() -> Test,
    ) -> Test<T> {
        let (reached, arrived) = mpsc::channel();
        let (go, wait) = mpsc::channel();
        *self.0.lock().map_err(|_| "hold")? = Some((reached, wait));
        std::thread::scope(|scope| {
            let attempt = scope.spawn(|| {
                let answer = attempt();
                // An attempt refused before its check lets the race go too.
                drop(self.0.lock().ok().and_then(|mut held| held.take()));
                answer
            });
            let raced = arrived
                .recv()
                .map_err(|_| "no check was reached".into())
                .and_then(|()| race());
            drop(go);
            let answer = attempt.join().map_err(|_| "the attempt panicked")?;
            raced.map(|()| answer)
        })
    }
}

/// `builder` with the desk's checks: a rendering has pages, a field is active
/// and each of its tiles holds something.
pub(super) fn checked<P>(builder: HomeBuilder<P>, hold: &Hold) -> HomeBuilder<P>
where
    P: worth_query_decl::WorthProgram
        + Declares<worth_query_decl::Action, Print>
        + Declares<worth_query_decl::Entity, Quote>
        + Declares<worth_query_decl::Entity, Artifact>
        + Declares<worth_query_decl::Entity, Restricted>
        + Declares<worth_query_decl::Producer, Briefing>
        + Declares<worth_query_decl::Producer, Grid>
        + Declares<worth_query_decl::Entity, Rendering>
        + Declares<worth_query_decl::Entity, Scan>
        + Declares<worth_query_decl::Entity, Field>,
{
    let (rendered, scanned, solved) = (hold.clone(), hold.clone(), hold.clone());
    builder
        .approval_case::<Print>(|reads, _, input| {
            Ok(reads.case(PrintCase {
                rendering: reads.answer_ref(input.rendering)?,
            }))
        })
        .recipe::<Briefing>(Briefing::evaluate)
        .recipe::<Grid>(Grid::evaluate)
        .admit_answer::<Rendering>(move |brief, pages, parts, work| {
            rendered.pass();
            assert!(parts.is_empty());
            // Even a check that swallows its stop cannot publish.
            let _ignored = work.charge(u64::from(*pages), ChargedBytes::ZERO);
            if *pages == 0 {
                let quote = brief.quote;
                return Err(AnswerRejection::refused(Refused::Blank { quote }));
            }
            Ok(())
        })
        .admit_answer::<Scan>(move |_, _, _, _| {
            scanned.pass();
            Ok(())
        })
        .admit_answer::<Field>(move |_, active, parts, work| {
            solved.pass();
            tiled(*active, parts, work)
        })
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

/// What outlives a closed home.
pub struct Remains<'a> {
    pub clock: &'a Arc<ManualClock>,
    pub disk: &'a RamDisk,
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
    pub hold: Hold,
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
        Self::with(plan, |config| config)
    }

    /// As [`World::crashing`], opened as `configure` leaves its config.
    pub fn with(
        plan: worth_store::FaultPlan,
        configure: impl FnOnce(HomeConfig) -> HomeConfig,
    ) -> Test<Self> {
        let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)));
        let disk = RamDisk::new();
        let media = RamMedia::with_faults(&disk, plan);
        let builder = Home::<Desk>::builder(media, configure(config(HOME, &clock)));
        Self::opened(clock, disk, builder)
    }

    /// The world of a new home `builder` opens.
    pub fn opened(
        clock: Arc<ManualClock>,
        disk: RamDisk,
        builder: HomeBuilder<Desk>,
    ) -> Test<Self> {
        let hold = Hold::default();
        let (home, _) = checked(builder, &hold).open()?;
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
            hold,
        })
    }

    /// Crashes the home and opens it again, with a new recovery epoch.
    pub fn crash_and_reopen(self) -> Test<Self> {
        self.reopened(|w, home| {
            drop(home);
            w.disk.crash();
            Ok(Home::<Desk>::builder(
                RamMedia::new(w.disk),
                config(HOME, w.clock),
            ))
        })
    }

    /// Closes the home, lets `change` at what it stored, and opens it again.
    pub fn changed(self, change: impl FnOnce(&RamDisk, HomeConfig) -> Test) -> Test<Self> {
        self.reopened(|w, home| {
            home.close()?;
            drop(home);
            change(w.disk, config(HOME, w.clock))?;
            Ok(Home::<Desk>::builder(
                RamMedia::new(w.disk),
                config(HOME, w.clock),
            ))
        })
    }

    /// The same desk over the home `next` builds once this one is gone.
    pub fn reopened(
        self,
        next: impl FnOnce(Remains<'_>, Home<Desk>) -> Test<HomeBuilder<Desk>>,
    ) -> Test<Self> {
        let Self {
            clock,
            disk,
            custody,
            home,
            jobs,
            people,
            hold,
        } = self;
        drop(jobs);
        let remains = Remains {
            clock: &clock,
            disk: &disk,
        };
        let (home, _) = checked(next(remains, home)?, &hold).open()?;
        let jobs = JobHost::open(home.clone(), custody.signer()?)?;
        Ok(Self {
            clock,
            disk,
            custody,
            home,
            jobs,
            people,
            hold,
        })
    }

    pub fn advance(&self, by: Duration) -> Test {
        Ok(self.clock.advance(by)?)
    }

    /// Ana asks for a rendering of quote `quote`, dispatched on `authority`.
    pub fn request(&self, quote: u64, authority: JobAuthority) -> Test<JobId> {
        let options = JobOptions {
            authority,
            timeout: LEASE,
            max_attempts: 3,
        };
        self.request_with(quote, options)
    }

    pub fn request_with(&self, quote: u64, options: JobOptions) -> Test<JobId> {
        Ok(self.ask::<Render>(Quote::of(quote), options)?.1)
    }

    /// Ana's question of kind `J` about `quote`, on `MAIN`.
    pub fn ask<J: Asks>(
        &self,
        quote: Quote,
        options: JobOptions,
    ) -> Test<(EntityRef<J::Answer>, JobId)> {
        let ana = self.home.session(self.people.ana)?;
        Ok(J::ask(&self.jobs, &ana, quoted(&ana, quote)?, options)?)
    }

    pub fn workload(&self) -> JobAuthority {
        JobAuthority::Workload(self.people.robot)
    }

    pub fn delegated(&self) -> JobAuthority {
        JobAuthority::Delegated {
            agent: self.people.bot,
            grant: worth_query_host::grant_named(b"bot<-ana"),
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

    /// How many renderings came back to `MAIN`, whether or not the question
    /// they answered still stands.
    pub fn renderings(&self) -> Test<usize> {
        Ok(rendered(&self.home.session(self.people.reader)?)?.len())
    }
}

impl Quote {
    /// Quote `number`, asking a solver for tiles `number` and the next.
    pub fn of(number: u64) -> Self {
        Self {
            number,
            wanted: vec![number, number + 1].into(),
            until: None,
            first: None,
            second: None,
            sealed: None,
        }
    }
}

/// The desk's row of `quote`, filed once under everything it says.
pub(super) fn quoted(session: &Session<Desk>, quote: Quote) -> Test<EntityRef<Quote>> {
    let refs = [quote.first, quote.second].map(|file| file.map(|file| file.id()));
    let named = (
        quote.number,
        quote.sealed.map(|file| file.id()),
        quote.until,
    );
    let key = format!("{named:?}{refs:?}{:?}", quote.wanted.tiles);
    let row = EntityRef::keyed(SCOPE, key.as_bytes());
    if session.pin()?.exists(row)? {
        return Ok(row);
    }
    let mut quote = Some(quote);
    let acted = session.try_act::<Edit, _, Error>(Run::Fresh, session.principal(), None, |d| {
        let quote = quote.take().ok_or(Error::InvalidConfig)?;
        Ok(d.in_scope(SCOPE).insert_keyed(key.as_bytes(), quote)?)
    })?;
    Ok(acted.executed()?.0)
}

/// A kind asked about a quote.
pub trait Asks: WorthJob {
    /// Asks its question about `quote` as `session` and dispatches it.
    fn ask(
        jobs: &JobHost<Desk>,
        session: &Session<Desk>,
        quote: EntityRef<Quote>,
        options: JobOptions,
    ) -> Result<(EntityRef<Self::Answer>, JobId), Error>;
}

macro_rules! asks {
    ($($kind:ty),*) => {$(
        impl Asks for $kind {
            fn ask(
        jobs: &JobHost<Desk>,
                session: &Session<Desk>,
                quote: EntityRef<Quote>,
                options: JobOptions,
            ) -> Result<(EntityRef<Self::Answer>, JobId), Error> {
                let acted =
                    session.try_act::<Request, _, Error>(Run::Fresh, quote.id(), None, |d| {
                        let asked = d.ask::<<$kind as WorthJob>::Answer>(quote)?;
                        Ok((asked.row(), jobs.dispatch::<$kind>(d, &asked, options)?))
                    })?;
                Ok(acted.executed()?.0)
            }
        }
    )*};
}

asks!(
    Render,
    Unlimited,
    Proof,
    Extract,
    Import,
    Single,
    Solve,
    ImportField,
    Export,
    Archive
);

/// The page count of every rendering that came back to `session`'s branch,
/// whether or not the question it answered still stands.
pub(super) fn rendered(session: &Session<Desk>) -> Test<Vec<u32>> {
    let pin = session.pin()?;
    let mut pages = Vec::new();
    for row in pin.query_all(Renderings)? {
        match pin.standing(row.id()?)? {
            Some(Standing::Current(found)) => pages.push(*found.value()),
            Some(Standing::Retired(found)) => pages.extend(found.historical().copied()),
            Some(Standing::Open | Standing::Expired { .. }) | None => {}
        }
    }
    pages.sort_unstable();
    Ok(pages)
}

/// Ana and the robot hold rights on the scope's rows; the bot holds them
/// only through Ana's delegable grant. Each also holds `MAIN` itself, to
/// enter it, commit to it and keep job records there.
pub(super) fn enroll(home: &Home<Desk>) -> Test<People> {
    let branch = Rights::of(&[
        Ability::Enter,
        Ability::Commit,
        Ability::Read,
        Ability::Write,
    ]);
    let rows = Rights::of(&[Ability::Read, Ability::Write]);
    let mut enrolled = Vec::new();
    for name in ["ana", "bot", "robot", "reader"] {
        let who = home.govern(|tx| tx.set_principal(name.as_bytes(), true))?.0;
        let main = format!("{name}@main");
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(main.as_bytes()),
                who,
                branch,
                GrantTarget::Branch(MAIN),
            ))
        })?;
        enrolled.push(who);
    }
    let [ana, bot, robot, reader] = enrolled[..] else {
        return Err("four principals".into());
    };
    let scope = GrantTarget::Scope(SCOPE);
    home.govern(|tx| {
        tx.grant(&Grant::allow(worth_query_host::grant_named(b"ana"), ana, rows, scope).delegable())
    })?;
    home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"robot"),
            robot,
            rows,
            scope,
        ))
    })?;
    let reads = Rights::of(&[Ability::Read]);
    home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"reader"),
            reader,
            reads,
            scope,
        ))
    })?;
    home.govern(|tx| {
        tx.grant(
            &Grant::allow(worth_query_host::grant_named(b"bot<-ana"), bot, rows, scope)
                .delegated_from(worth_query_host::grant_named(b"ana")),
        )
    })?;
    Ok(People {
        ana,
        bot,
        robot,
        reader,
    })
}
