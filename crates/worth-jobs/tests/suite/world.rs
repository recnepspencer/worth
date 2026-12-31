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
    WorthBinaryValue, WorthEntity, WorthQuery,
};
use worth_query_host::{
    AnswerRejection, ChargedBytes, Confined, CursorKey, Grant, GrantTarget, Home, HomeBuilder,
    HomeConfig, HomeId, HomeWorker, KmsScope, LocalKmsProvider, ManualClock, RamDisk, RamMedia,
    Run, Session, Standing, MAIN,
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
#[worth(name = "desk.sheet")]
pub struct Sheet {
    pub pages: u32,
}

/// The tiles a solver is asked for.
#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "desk.wanted")]
pub struct Wanted {
    pub tiles: Vec<u64>,
}

impl From<Vec<u64>> for Wanted {
    fn from(tiles: Vec<u64>) -> Self {
        Self { tiles }
    }
}

/// A quote, with the files a worker needs to answer questions about it.
#[derive(WorthEntity)]
#[worth(name = "desk.quote")]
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
#[worth(name = "desk.brief")]
pub struct Brief {
    pub quote: u64,
    pub files: Vec<BlobField<Sheet>>,
}

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "desk.render_refusal")]
pub enum Refused {
    #[worth(say = "quote {quote} was rendered as no pages")]
    Blank { quote: u64 },
}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "desk.briefing", question = EntityRef<Quote>, output = Brief, refusal = Refused,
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
#[derive(WorthEntity)]
#[worth(name = "desk.rendering", answers = Briefing)]
pub struct Rendering {
    pub quote: EntityRef<Quote>,
    #[worth(evidence)]
    pub asked: EvidenceRef<Briefing>,
    #[worth(answer = job)]
    pub pages: Option<u32>,
}

#[derive(WorthQuery)]
#[worth(name = "desk.renderings", from = Rendering, ability = Read, order_by(quote))]
pub struct Renderings;

/// Asks for a job's answer and dispatches it in the same commit.
#[derive(WorthAction)]
#[worth(
    name = "desk.request",
    writes(Rendering, Field, Scan, JobRun),
    effect = external
)]
pub struct Request {}

/// Edits the desk's own rows.
#[derive(WorthAction)]
#[worth(name = "desk.edit", writes(Quote, Artifact, Restricted, Worker, Tile))]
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
    recipes: [Briefing, Grid],
    effects: [
        JobDispatch<Solve>, JobDispatch<ImportField>, JobDispatch<Archive>, JobDispatch<Render>, JobDispatch<Export>,JobDispatch<Proof>,
        JobDispatch<Extract>, JobDispatch<Import>, JobDispatch<Single>, JobDispatch<Unlimited>,
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[derive(WorthEntity)]
#[worth(name = "desk.print_case")]
pub struct PrintCase {
    rendering: worth_query_decl::AnswerRef<Rendering>,
}

#[derive(worth_query_decl::WorthApprovalCase)]
#[worth(name = "desk.print_case_of", reads(Rendering::QUOTE), subject = Rendering, output = PrintCase)]
pub struct PrintCaseOf;

const REVIEW: worth_query_decl::QuorumExpr = worth_query_decl::QuorumExpr::AtLeast {
    count: std::num::NonZeroU8::MIN,
    ability: Ability::Approve,
    distinct_from_authors: true,
};

#[derive(WorthAction)]
#[worth(name = "desk.print", writes(Quote::WANTED), quorum = REVIEW, approves = PrintCaseOf)]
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

mod operations;
mod workers;
pub(super) use workers::{enroll, quoted, rendered, Asks};
