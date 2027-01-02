//! A purchase desk whose quotes are rendered outside the home: a user asks
//! what a quote needs rendered, a worker renders it, and its page count lands
//! as the value of that very question through the fenced admission.
use std::error::Error as StdError;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use worth_jobs::{
    AdmissionMode, Error, JobAuthority, JobDispatch, JobDispatcher, JobHost, JobId, JobOptions,
    JobRun, LeasedJob, WorthJob,
};
use worth_query_decl::lowering::Declares;
use worth_query_decl::{
    worth_program, Ability, BlobField, BoundedString, BoundedVec, BranchAuthorization, EntityId,
    EntityRef, EvidenceRef, InlineBytes, ProducerRefusal, PurposeId, RebacPolicy, Rights, ScopeKey,
    Timestamp, WorthBinaryValue, WorthEntity, WorthKey,
};
use worth_query_host::{
    ChargedBytes, Draft, Error as HostError, Grant, GrantTarget, Home, HomeId, KmsScope, Reads,
    Session, StagedBlobId, Standing, MAIN,
};
use worth_query_open::{
    AnswerRejection, CursorKey, HomeBuilder, HomeConfig, LocalKmsProvider, ManualClock, RamDisk,
    RamMedia,
};
use worth_query_ops::{HomeWorker, OpsDraftExt, PlatformRecordGrant};
use worth_sso::HybridSigningKey;
use worth_value::{MasterKey, SecretBinding, SecretEnvelope};

use super::attempt_custody::Worker;
use super::input_blobs::witnessed::{self, JointFile, JointFiles, ReadJoint, Source};
use super::input_blobs::Restricted;
use super::lifecycle::Proof;
use super::output_families::{
    recalled_fields::FieldBytes, tiled, Field, Fields, Grid, ImportField, Solve, Tile, Tiles,
    Unlimited,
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

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthKey)]
#[worth(name = "desk.quote_key", version = 1, life = owner)]
pub struct QuoteKey(pub BoundedString<4096>);

/// A quote, with the files a worker needs to answer questions about it.
#[derive(WorthEntity)]
#[worth(name = "desk.quote", keyed = QuoteKey)]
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
    #[worth(weak_ref = "a joint file may be absent or undisclosed to the requester")]
    pub source: Option<Source>,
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

#[worth_query_decl::question(name = "desk.briefing", question = EntityRef<Quote>,  output = Brief, refusal = Refused,
        uses(ReadJoint), memo(Quote::SOURCE, JointFile::DATA, JointFile::LABEL, Quote::NUMBER, Quote::FIRST, Quote::SECOND, Quote::SEALED, Artifact::DATA,
        Restricted::DATA))]
pub struct Briefing;

/// The files `quote` names, in order.
pub(super) fn files<P, W>(
    r: &Reads<'_, P, W>,
    quote: EntityRef<Quote>,
) -> Result<Vec<BlobField<Sheet>>, worth_query_host::Error>
where
    P: Declares<worth_query_decl::lowering::Entity, Quote>
        + Declares<worth_query_decl::lowering::Entity, Artifact>
        + Declares<worth_query_decl::lowering::Entity, Restricted>,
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
        r: &Reads<'_, P, Self>,
        quote: &EntityRef<Quote>,
    ) -> Result<
        Brief,
        worth_query_host::Demanded<<Self as worth_query_decl::lowering::WorthProducer>::Refusal>,
    >
    where
        P: worth_query_decl::lowering::Declares<worth_query_decl::lowering::Entity, Quote>
            + worth_query_decl::lowering::Declares<worth_query_decl::lowering::Entity, Artifact>
            + Declares<worth_query_decl::lowering::Entity, Restricted>
            + Declares<worth_query_decl::lowering::Entity, JointFile>
            + Declares<worth_query_decl::lowering::Query, JointFiles>,
    {
        let quote = *quote;
        let number = r.field(quote, Quote::NUMBER)?.present();
        let mut files = files(r, quote)?;
        if let Some(source) = r.field(quote, Quote::SOURCE)?.present().flatten() {
            files.push(source.read(r)?);
        }
        Ok(Brief {
            quote: number.ok_or_else(|| worth_query_host::Error::not_found_entity(quote.id()))?,
            files,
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

#[worth_query_decl::listing(name = "desk.renderings", from = Rendering, ability = Read, order_by(quote))]
pub struct Renderings;

/// Optional test hooks resource for `Desk` actions (aborted id capture & foreign grant probe).
#[derive(Clone, Default)]
pub struct DeskHooks {
    pub aborted_job: Arc<Mutex<Option<JobId>>>,
    pub foreign_grant: Arc<Mutex<Option<(Arc<PlatformRecordGrant<Desk>>, JobRun)>>>,
}

#[derive(Clone, Copy, Debug, WorthBinaryValue)]
#[worth(name = "desk.job_kind")]
#[repr(u8)]
pub enum DeskJobKind {
    Render = 0,
    Unlimited = 1,
    Proof = 2,
    Extract = 3,
    Import = 4,
    Single = 5,
    Solve = 6,
    ImportField = 7,
    Export = 8,
    Archive = 9,
}

#[derive(Clone, Copy, Debug, WorthBinaryValue)]
#[worth(name = "desk.job_authority")]
#[repr(u8)]
pub enum DeskAuthority {
    Workload { principal: [u8; 16] } = 0,
    DelegatedBotScope { agent: [u8; 16] } = 1,
}

impl DeskAuthority {
    pub fn from_authority(authority: JobAuthority) -> Result<Self, Error> {
        match authority {
            JobAuthority::Workload(principal) => Ok(Self::Workload {
                principal: principal.to_le_bytes(),
            }),
            JobAuthority::Delegated { agent, .. } => Ok(Self::DelegatedBotScope {
                agent: agent.to_le_bytes(),
            }),
        }
    }

    fn into_authority(self) -> JobAuthority {
        match self {
            Self::Workload { principal } => {
                JobAuthority::Workload(EntityId::from_le_bytes(principal))
            }
            Self::DelegatedBotScope { agent } => JobAuthority::Delegated {
                agent: EntityId::from_le_bytes(agent),
                grant: worth_query_host::grant_named(b"bot<-ana"),
                target: GrantTarget::Scope(SCOPE),
            },
        }
    }
}

/// Files a keyed `Quote` row in `SCOPE`.
#[worth_query_host::action(name = "desk.file_quote", writes(Quote))]
pub fn file_quote(
    d: &mut Draft<'_, Desk, FileQuote>,
    key: BoundedString<4096>,
    number: u64,
    wanted: Wanted,
    until: Option<Timestamp>,
    first: Option<EntityRef<Artifact>>,
    second: Option<EntityRef<Artifact>>,
    sealed: Option<EntityRef<Restricted>>,
) -> Result<EntityRef<Quote>, HostError> {
    d.in_scope(SCOPE).insert_keyed(
        &QuoteKey(key),
        Quote {
            number,
            wanted,
            until,
            first,
            second,
            sealed,
            source: None,
        },
    )
}

/// Asks for a job's answer and dispatches it in the same commit.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="desk.answer_identity",version=1,life=owner)]
pub struct AnswerIdentity([u8; 16]);

#[worth_query_host::action(
    name = "desk.request",
    subject = quote,
    writes(Rendering, Field, Scan),
    effect = external,
    with = JobDispatcher<Desk>
)]
pub fn request_job(
    d: &mut Draft<'_, Desk, RequestJob>,
    jobs: &JobDispatcher<Desk>,
    quote: EntityRef<Quote>,
    kind: DeskJobKind,
    authority: DeskAuthority,
    timeout_secs: u64,
    timeout_nanos: u32,
    deadline: Option<Timestamp>,
    max_attempts: u32,
) -> Result<(AnswerIdentity, JobId), Error> {
    let options = JobOptions {
        deadline,
        authority: authority.into_authority(),
        timeout: Duration::new(timeout_secs, timeout_nanos),
        max_attempts,
    };
    match kind {
        DeskJobKind::Render => {
            let asked = d.request_answer::<Rendering>(quote)?;
            Ok((
                AnswerIdentity(asked.row().id().to_le_bytes()),
                jobs.dispatch::<Render>(d, &asked, options)?,
            ))
        }
        DeskJobKind::Unlimited => {
            let asked = d.request_answer::<Field>(quote)?;
            Ok((
                AnswerIdentity(asked.row().id().to_le_bytes()),
                jobs.dispatch::<Unlimited>(d, &asked, options)?,
            ))
        }
        DeskJobKind::Proof => {
            let asked = d.request_answer::<Rendering>(quote)?;
            Ok((
                AnswerIdentity(asked.row().id().to_le_bytes()),
                jobs.dispatch::<Proof>(d, &asked, options)?,
            ))
        }
        DeskJobKind::Extract => {
            let asked = d.request_answer::<Rendering>(quote)?;
            Ok((
                AnswerIdentity(asked.row().id().to_le_bytes()),
                jobs.dispatch::<Extract>(d, &asked, options)?,
            ))
        }
        DeskJobKind::Import => {
            let asked = d.request_answer::<Rendering>(quote)?;
            Ok((
                AnswerIdentity(asked.row().id().to_le_bytes()),
                jobs.dispatch::<Import>(d, &asked, options)?,
            ))
        }
        DeskJobKind::Single => {
            let asked = d.request_answer::<Rendering>(quote)?;
            Ok((
                AnswerIdentity(asked.row().id().to_le_bytes()),
                jobs.dispatch::<Single>(d, &asked, options)?,
            ))
        }
        DeskJobKind::Solve => {
            let asked = d.request_answer::<Field>(quote)?;
            Ok((
                AnswerIdentity(asked.row().id().to_le_bytes()),
                jobs.dispatch::<Solve>(d, &asked, options)?,
            ))
        }
        DeskJobKind::ImportField => {
            let asked = d.request_answer::<Field>(quote)?;
            Ok((
                AnswerIdentity(asked.row().id().to_le_bytes()),
                jobs.dispatch::<ImportField>(d, &asked, options)?,
            ))
        }
        DeskJobKind::Export => {
            let asked = d.request_answer::<Field>(quote)?;
            Ok((
                AnswerIdentity(asked.row().id().to_le_bytes()),
                jobs.dispatch::<Export>(d, &asked, options)?,
            ))
        }
        DeskJobKind::Archive => {
            let asked = d.request_answer::<Scan>(quote)?;
            Ok((
                AnswerIdentity(asked.row().id().to_le_bytes()),
                jobs.dispatch::<Archive>(d, &asked, options)?,
            ))
        }
    }
}

/// Asks for a rendering without dispatching any job.
#[worth_query_host::action(name = "desk.ask_unsent_rendering", subject = quote, writes(Rendering))]
pub fn ask_unsent_rendering(
    d: &mut Draft<'_, Desk, AskUnsentRendering>,
    quote: EntityRef<Quote>,
) -> Result<EntityRef<Rendering>, HostError> {
    Ok(d.request_answer::<Rendering>(quote)?.row())
}

/// Dispatches both a staged `Import` and a direct `Render` for one `Rendering`.
#[worth_query_host::action(
    name = "desk.ask_staged_and_direct",
    subject = quote,
    writes(Rendering),
    effect = external,
    with = JobDispatcher<Desk>
)]
pub fn ask_staged_and_direct(
    d: &mut Draft<'_, Desk, AskStagedAndDirect>,
    jobs: &JobDispatcher<Desk>,
    quote: EntityRef<Quote>,
    importer: [u8; 16],
    robot: [u8; 16],
    timeout_micros: u64,
) -> Result<(JobId, JobId), Error> {
    let asked = d.request_answer::<Rendering>(quote)?;
    let options = |agent| JobOptions {
        deadline: None,
        authority: JobAuthority::Workload(EntityId::from_le_bytes(agent)),
        timeout: Duration::from_micros(timeout_micros),
        max_attempts: 3,
    };
    Ok((
        jobs.dispatch::<Import>(d, &asked, options(importer))?,
        jobs.dispatch::<Render>(d, &asked, options(robot))?,
    ))
}

/// Dispatches a `Render` and then aborts the transaction, recording the rolled-back `JobId`.
#[worth_query_host::action(
    name = "desk.ask_aborted_render",
    subject = quote,
    writes(Rendering),
    effect = external,
    with = (JobDispatcher<Desk>, DeskHooks)
)]
pub fn ask_aborted_render(
    d: &mut Draft<'_, Desk, AskAbortedRender>,
    jobs: &JobDispatcher<Desk>,
    hooks: &DeskHooks,
    quote: EntityRef<Quote>,
    workload: [u8; 16],
    timeout_micros: u64,
    max_attempts: u32,
) -> Result<(), Error> {
    let asked = d.request_answer::<Rendering>(quote)?;
    let options = JobOptions {
        deadline: None,
        authority: JobAuthority::Workload(EntityId::from_le_bytes(workload)),
        timeout: Duration::from_micros(timeout_micros),
        max_attempts,
    };
    let job = jobs.dispatch::<Render>(d, &asked, options)?;
    if let Ok(mut slot) = hooks.aborted_job.lock() {
        *slot = Some(job);
    }
    Err(Error::InvalidConfig)
}

/// Attempts to write a platform record with a foreign home's grant.
#[worth_query_host::action(
    name = "desk.probe_foreign_grant",
    writes(Rendering),
    with = DeskHooks
)]
pub fn probe_foreign_grant(
    d: &mut Draft<'_, Desk, ProbeForeignGrant>,
    hooks: &DeskHooks,
) -> Result<(), HostError> {
    let (grant, row) = hooks
        .foreign_grant
        .lock()
        .ok()
        .and_then(|mut g| g.take())
        .ok_or_else(|| HostError::unsupported("probe", "missing grant"))?;
    d.put_platform_record(&grant, row)
}

/// Encodes a `StagedBlobId` for passing into an installed action.
pub fn encode_staged(staged: &StagedBlobId) -> Result<InlineBytes<64>, Error> {
    let encoded = worth_value::encode_column(staged).map_err(|_| Error::InvalidConfig)?;
    InlineBytes::new(encoded.as_bytes()).map_err(|_| Error::InvalidConfig)
}

/// Inserts or updates an `Artifact` and attaches a staged blob.
#[worth_query_host::action(name = "desk.attach_artifact", writes(Artifact))]
pub fn attach_artifact(
    d: &mut Draft<'_, Desk, AttachArtifact>,
    existing: Option<EntityRef<Artifact>>,
    staged_bytes: InlineBytes<64>,
) -> Result<EntityRef<Artifact>, HostError> {
    let ticket: StagedBlobId = worth_query_ops::decode_admitted(
        staged_bytes.as_bytes(),
        worth_query_ops::DecodeBudget::STORED,
    )
    .map_err(|_| HostError::unsupported("staged", "invalid staged blob id"))?;
    let id = match existing {
        Some(id) => id,
        None => d.in_scope(SCOPE).insert(Artifact { data: None })?,
    };
    d.attach_blob(id, Artifact::DATA, ticket)?;
    Ok(id)
}

/// Clears an `Artifact`'s data field.
#[worth_query_host::action(name = "desk.clear_artifact", writes(Artifact::DATA))]
pub fn clear_artifact(
    d: &mut Draft<'_, Desk, ClearArtifact>,
    artifact: EntityRef<Artifact>,
) -> Result<(), HostError> {
    d.set(artifact, Artifact::DATA, None)
}

/// Inserts a `Restricted` row and attaches a staged blob.
#[worth_query_host::action(name = "desk.attach_restricted", writes(Restricted))]
pub fn attach_restricted(
    d: &mut Draft<'_, Desk, AttachRestricted>,
    label: u64,
    staged_bytes: InlineBytes<64>,
) -> Result<EntityRef<Restricted>, HostError> {
    let ticket: StagedBlobId = worth_query_ops::decode_admitted(
        staged_bytes.as_bytes(),
        worth_query_ops::DecodeBudget::STORED,
    )
    .map_err(|_| HostError::unsupported("staged", "invalid staged blob id"))?;
    let id = d.in_scope(SCOPE).insert(Restricted { label, data: None })?;
    d.attach_blob(id, Restricted::DATA, ticket)?;
    Ok(id)
}

/// Updates a `Quote`'s number.
#[worth_query_host::action(name = "desk.set_quote_number", subject = quote, writes(Quote::NUMBER))]
pub fn set_quote_number(
    d: &mut Draft<'_, Desk, SetQuoteNumber>,
    quote: EntityRef<Quote>,
    number: u64,
) -> Result<(), HostError> {
    d.set(quote, Quote::NUMBER, number)
}

/// Updates a `Quote`'s wanted tiles.
#[worth_query_host::action(name = "desk.set_quote_wanted", subject = quote, writes(Quote::WANTED))]
pub fn set_quote_wanted(
    d: &mut Draft<'_, Desk, SetQuoteWanted>,
    quote: EntityRef<Quote>,
    wanted: Wanted,
) -> Result<(), HostError> {
    d.set(quote, Quote::WANTED, wanted)
}

/// Releases retired tile payloads of a `Field`.
#[worth_query_host::action(
    name = "desk.release_tiles",
    subject = quote,
    writes(Tile),
    with = JobDispatcher<Desk>
)]
pub fn release_tiles(
    d: &mut Draft<'_, Desk, ReleaseTiles>,
    jobs: &JobDispatcher<Desk>,
    quote: EntityRef<Quote>,
    field: EntityRef<Field>,
    keys: BoundedVec<u64, 16>,
) -> Result<(), Error> {
    let _ = quote;
    worth_jobs::release_parts(jobs, d, field, keys.as_slice())
}

worth_program! {
    pub struct Desk;
    name: "desk",
    version: 1,
    resources: [JobDispatcher<Desk>, DeskHooks],

    declare: [
        super::staging_races::Conditional, super::staging_races::OptionalVote,
        super::staging_races::Reviewed,
        Quote, Rendering, Scan, Artifact, Restricted, Worker, Field, Tile,
        FileQuote, RequestJob, AskUnsentRendering, AskStagedAndDirect, AskAbortedRender,
        ProbeForeignGrant, AttachArtifact, ClearArtifact, AttachRestricted,
        SetQuoteNumber, SetQuoteWanted, ReleaseTiles, Print, PrintCaseOf,
        JobRun, Renderings, Fields, Tiles, FieldBytes,
        JobDispatch<Solve>, JobDispatch<ImportField>, JobDispatch<Archive>, JobDispatch<Render>,
        JobDispatch<Export>, JobDispatch<Proof>, JobDispatch<Extract>, JobDispatch<Import>,
        JobDispatch<Single>, JobDispatch<Unlimited>,
        Briefing, Grid, JointFile, JointFiles, ReadJoint,
        witnessed::MakeWitnesses, witnessed::PublishFile, witnessed::ChooseSource, witnessed::ChangeWitness,
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[derive(WorthEntity)]
#[worth(binary, name = "desk.print_case")]
pub struct PrintCase {
    rendering: worth_query_decl::lowering::AnswerRef<Rendering>,
}

#[worth_query_host::read(name = "desk.print_case_of")]
pub fn print_case_of(
    reads: &worth_query_host::Reads,
    quote: EntityRef<Quote>,
    rendering: EntityRef<Rendering>,
) -> worth_query_host::Answer<PrintCase> {
    let _ = quote;
    Ok(PrintCase {
        rendering: reads.answer_ref(rendering)?,
    })
}
const REVIEW: worth_query_decl::QuorumExpr = worth_query_decl::QuorumExpr::AtLeast {
    count: std::num::NonZeroU8::MIN,
    ability: Ability::Approve,
    distinct_from_authors: true,
};

#[worth_query_host::action(
    name = "desk.print",
    subject = quote,
    writes(Quote::WANTED),
    quorum(REVIEW,reviewing=print_case_of,inputs(rendering))
)]
pub fn print(
    d: &mut Draft<'_, Desk, Print>,
    quote: EntityRef<Quote>,
    rendering: EntityRef<Rendering>,
) -> Result<(), HostError> {
    let _ = rendering;
    d.set(quote, Quote::WANTED, vec![5].into())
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
        + Declares<worth_query_decl::lowering::Action, Print>
        + Declares<worth_query_decl::lowering::Entity, Quote>
        + Declares<worth_query_decl::lowering::Entity, Artifact>
        + Declares<worth_query_decl::lowering::Entity, Restricted>
        + Declares<worth_query_decl::lowering::Entity, JointFile>
        + Declares<worth_query_decl::lowering::Query, JointFiles>
        + Declares<worth_query_decl::lowering::Producer, ReadJoint>
        + Declares<worth_query_decl::lowering::Producer, Briefing>
        + Declares<worth_query_decl::lowering::Producer, Grid>
        + Declares<worth_query_decl::lowering::Entity, Rendering>
        + Declares<worth_query_decl::lowering::Entity, Scan>
        + Declares<worth_query_decl::lowering::Entity, Field>,
{
    let (rendered, scanned, solved) = (hold.clone(), hold.clone(), hold.clone());
    builder
        .bind_recipe::<ReadJoint>(|r, row| Ok(r.row(*row)?.data))
        .bind_recipe::<Briefing>(Briefing::evaluate)
        .bind_recipe::<Grid>(Grid::evaluate)
        .bind_answer_check::<Rendering>(move |brief, pages, parts, work| {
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
        .bind_answer_check::<Scan>(move |_, _, _, _| {
            scanned.pass();
            Ok(())
        })
        .bind_answer_check::<Field>(move |_, active, parts, work| {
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
    pub hooks: DeskHooks,
}

pub fn config(id: HomeId, clock: &Arc<ManualClock>) -> HomeConfig {
    HomeConfig::new(id, clock.clone(), CursorKey::new([7; 32]))
}

mod operations;
pub use operations::Asks;
pub(super) use operations::{quoted, rendered};
