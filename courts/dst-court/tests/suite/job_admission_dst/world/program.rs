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

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "desk.brief", question = EntityRef<Quote>, reads(Quote::NUMBER), memo(Quote::NUMBER),
        output = u64)]
pub struct Brief;

impl Brief {
    fn evaluate(
        reads: &Confined<'_, Desk, Self>,
        quote: &EntityRef<Quote>,
    ) -> Result<u64, worth_query_host::Demanded<<Self as worth_query_decl::WorthProducer>::Refusal>>
    {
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

#[derive(WorthQuery)]
#[worth(name = "desk.renderings", from = Rendering, ability = Read, order_by(quote))]
pub struct Renderings;

/// Asks for a job's answer and dispatches it in the same commit.
#[derive(WorthAction)]
#[worth(name = "desk.request", writes(Rendering, Mesh, JobRun), effect = external)]
pub struct Request {}

/// Edits what the desk asks about.
#[derive(WorthAction)]
#[worth(name = "desk.edit", writes(Quote, Model))]
pub struct Edit {}

worth_program! {
    pub struct Desk;
    name: "desk",
    version: 1,
    entities: [Quote, Rendering, Model, Mesh, Block],
    records: [JobRun],
    queries: [Renderings, Meshes, Blocks],
    actions: [Request, Edit],
    recipes: [Brief, Grid],
    effects: [JobDispatch<Render>, JobDispatch<Staged>, JobDispatch<Solve>],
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
