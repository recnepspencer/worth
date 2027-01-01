use super::super::output_families::{solved, Block, Blocks, Grid, Mesh, Meshes, Model, Solve};
use super::*;

pub const HOME: HomeId = HomeId::from_bytes([42; 16]);
pub const FORK: HomeId = HomeId::from_bytes([43; 16]);
pub const SCOPE: ScopeKey = ScopeKey::__from_raw_storage(3);
pub const LEASE: i64 = 60_000_000;
pub const MAX_ATTEMPTS: u32 = 3;
pub const MOST_JOBS: usize = 6;
/// The longest the ledger waits between two status questions about an
/// unsettled dispatch, and before it sends one proven not executed again:
/// its retry cap. A wait that falls due while no worker runs is taken at
/// the next pump's first drain.
pub const RETRY_CAP: i64 = 60_000_000;

/// What a rendering is asked about. Its worker is told the number alone.
#[derive(WorthEntity)]
#[worth(name = "desk.quote")]
pub struct Quote {
    pub number: u64,
}

#[worth_query_decl::question(name = "desk.brief", question = EntityRef<Quote>, memo(Quote::NUMBER),
        output = u64)]
pub struct Brief;

impl Brief {
    fn evaluate(
        reads: &Reads<'_, Desk, Self>,
        quote: &EntityRef<Quote>,
    ) -> Result<
        u64,
        worth_query_host::Demanded<<Self as worth_query_decl::lowering::WorthProducer>::Refusal>,
    > {
        let quote = *quote;
        let number = reads.field(quote, Quote::NUMBER)?.present();
        number
            .ok_or_else(|| worth_query_host::Error::not_found_entity(quote.id()))
            .map_err(Into::into)
    }
}

#[derive(WorthEntity)]
#[worth(name = "desk.rendering", answers = Brief)]
pub struct Rendering {
    pub quote: EntityRef<Quote>,
    #[worth(evidence)]
    pub asked: EvidenceRef<Brief>,
    #[worth(answer = job)]
    pub pages: Option<u32>,
}

#[worth_query_decl::listing(name = "desk.renderings", from = Rendering, ability = Read, order_by(quote))]
pub struct Renderings;

#[worth_query_host::action(name = "desk.insert_quote", writes(Quote))]
pub fn insert_quote(
    d: &mut worth_query_host::Draft<'_, Desk, InsertQuote>,
    number: u64,
) -> Result<EntityRef<Quote>, worth_query_host::Error> {
    d.in_scope(SCOPE).insert(Quote { number })
}

#[worth_query_host::action(name = "desk.set_quote_number", writes(Quote::NUMBER))]
pub fn set_quote_number(
    d: &mut worth_query_host::Draft<'_, Desk, SetQuoteNumber>,
    quote: EntityRef<Quote>,
    number: u64,
) -> Result<(), worth_query_host::Error> {
    d.set(quote, Quote::NUMBER, number)
}

#[worth_query_host::action(name = "desk.insert_model", writes(Model))]
pub fn insert_model(
    d: &mut worth_query_host::Draft<'_, Desk, InsertModel>,
    count: u32,
) -> Result<EntityRef<Model>, worth_query_host::Error> {
    d.in_scope(SCOPE).insert(Model { count })
}

#[worth_query_host::action(
    name = "desk.request_render",
    subject = quote,
    writes(Rendering),
    effect = external,
    with = worth_jobs::JobDispatcher<Desk>
)]
pub fn request_render(
    d: &mut worth_query_host::Draft<'_, Desk, RequestRender>,
    dispatcher: &worth_jobs::JobDispatcher<Desk>,
    quote: EntityRef<Quote>,
    agent_bytes: [u8; 16],
    delegated: bool,
    staged: bool,
    deadline: Option<Timestamp>,
) -> Result<JobId, Error> {
    let agent = EntityId::from_le_bytes(agent_bytes);
    let authority = if delegated {
        JobAuthority::Delegated {
            agent,
            grant: worth_query_host::grant_named(b"bot<-ana"),
            target: GrantTarget::Scope(SCOPE),
        }
    } else {
        JobAuthority::Workload(agent)
    };
    let options = JobOptions {
        deadline,
        authority,
        timeout: Duration::from_micros(LEASE.unsigned_abs()),
        max_attempts: MAX_ATTEMPTS,
    };
    let asked = d.request_answer::<Rendering>(quote)?;
    if staged {
        dispatcher.dispatch::<Staged>(d, &asked, options)
    } else {
        dispatcher.dispatch::<Render>(d, &asked, options)
    }
}

#[worth_query_host::action(
    name = "desk.request_solve",
    subject = model,
    writes(Mesh),
    effect = external,
    with = worth_jobs::JobDispatcher<Desk>
)]
pub fn request_solve(
    d: &mut worth_query_host::Draft<'_, Desk, RequestSolve>,
    dispatcher: &worth_jobs::JobDispatcher<Desk>,
    model: EntityRef<Model>,
    agent_bytes: [u8; 16],
) -> Result<JobId, Error> {
    let options = JobOptions {
        deadline: None,
        authority: JobAuthority::Workload(EntityId::from_le_bytes(agent_bytes)),
        timeout: Duration::from_secs(60),
        max_attempts: 3,
    };
    let asked = d.request_answer::<Mesh>(model)?;
    dispatcher.dispatch::<Solve>(d, &asked, options)
}

worth_program! {
    pub struct Desk;
    name: "desk",
    version: 1,
    resources: [worth_jobs::JobDispatcher<Desk>],
    declare: [
        Quote,
        Rendering,
        Model,
        Mesh,
        Block,
        InsertQuote,
        SetQuoteNumber,
        InsertModel,
        RequestRender,
        RequestSolve,
        JobRun,
        Renderings,
        Meshes,
        Blocks,
        JobDispatch<Render>,
        JobDispatch<Staged>,
        JobDispatch<Solve>,
        Brief,
        Grid,
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// Two intakes open at most; each lands only under another principal's
/// approval.
pub const INTAKE: StagingPolicy = StagingPolicy {
    branch_prefix: "intake/render",
    max_open_branches: 2,
    require_quorum: true,
};

pub struct Render;

impl WorthJob for Render {
    const DESTINATION: u64 = 0x5044_4601;
    const OPERATION: u64 = 1;
    const PURPOSE: PurposeId = PurposeId::new(7);
    const ADMISSION: AdmissionMode = AdmissionMode::Direct;
    type Answer = Rendering;
}

/// A rendering whose result is quarantined.
pub struct Staged;

impl WorthJob for Staged {
    const DESTINATION: u64 = 0x5044_4602;
    const OPERATION: u64 = 1;
    const PURPOSE: PurposeId = PurposeId::new(7);
    const ADMISSION: AdmissionMode = AdmissionMode::StagingBranch(INTAKE);
    type Answer = Rendering;
}

/// The desk's home on `disk`, not yet open, with the checks of its answers.
pub fn desk(media: RamMedia, config: HomeConfig) -> HomeBuilder<Desk> {
    worth_query_open::HomeBuilder::new(media, config)
        .provide_from(worth_jobs::JobDispatcher::open)
        .bind_recipe::<Brief>(Brief::evaluate)
        .bind_recipe::<Grid>(Grid::evaluate)
        .bind_answer_check::<Rendering>(|_, _, _, _| Ok(()))
        .bind_answer_check::<Mesh>(|asked, count, _, _| solved(*asked, *count))
}

/// Where a job stands, as the oracle saw it go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Pending,
    Running,
    Cancelled,
    DeadlinePassed,
    Completed,
    Refused,
    Dead,
}

/// Whose authority a job runs on, and whether it is staged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Workload,
    Delegated,
    Staged,
}

pub struct Job {
    pub id: JobId,
    pub kind: Kind,
    /// The quote it was asked about, the branch it was asked on, and
    /// whether that quote was edited there since, even back again.
    pub quote: EntityRef<Quote>,
    pub origin: BranchId,
    pub edited: bool,
    /// A staged job's intake once its result was quarantined, and whether
    /// that intake has since landed or been rejected.
    pub intake: Option<BranchId>,
    pub closed: bool,
    pub settled: Option<worth_jobs::IntakeDisposition>,
    /// The pages its intake holds: `MAIN`'s when it forked, and its own.
    pub holds: Vec<u32>,
    pub state: State,
    pub progress: u64,
    pub attempt: u64,
    pub expires: i64,
    pub deadline: Option<i64>,
    /// The attempt that landed and the pages it landed.
    pub landed: Option<(u64, u32)>,
    /// When the ledger had asked about the live attempt past its expiry
    /// by, at the latest, once a pump reached that instant.
    pub fenced_by: Option<i64>,
}

/// A lease the worker was handed, as the oracle read it off the dispatch.
pub struct Leased {
    pub job: usize,
    pub attempt: u64,
    pub epoch: u64,
    pub expires: i64,
    pub lease: SignedJobLease,
}

/// The home and what runs on it; gone only while it crashes.
pub struct Live {
    pub home: Home<Desk>,
    pub jobs: JobHost<Desk>,
    pub worker: HomeWorker<'static, Desk>,
    pub sent: Receiver<SignedJobLease>,
}

pub struct Custody {
    kms: LocalKmsProvider,
    scope: KmsScope,
    sealed: SecretEnvelope,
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
    pub(in super::super) fn new() -> Self {
        let kms = LocalKmsProvider::from_master_key(MasterKey::hybrid([9; 32]));
        let scope = KmsScope::new("desk.jobs").expect("a scope");
        let (_, sealed) = HybridSigningKey::create(&kms, binding(&scope)).expect("a lease key");
        Self { kms, scope, sealed }
    }

    pub fn signer(&self) -> HybridSigningKey {
        HybridSigningKey::open(&self.kms, binding(&self.scope), &self.sealed)
            .expect("the lease key")
    }
}

/// A principal the simulator may deactivate.
#[derive(Clone, Copy, Debug)]
pub enum Who {
    Robot,
    Bot,
    Ana,
    Importer,
}

/// The principals: the clerk requests, Ana delegates to the bot, which
/// also holds rights of its own, the robot is a workload acting on its
/// own grants, the reader reads.
pub struct People {
    pub clerk: EntityId,
    pub ana: EntityId,
    pub bot: EntityId,
    pub robot: EntityId,
    pub reader: EntityId,
    /// A staged workload: it enters and reads `MAIN`, and writes rows
    /// only on its intakes.
    pub importer: EntityId,
    /// Approves merges into `MAIN`.
    pub rev: EntityId,
    /// Merges into `MAIN` and deletes intakes.
    pub lead: EntityId,
}
