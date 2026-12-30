use super::super::output_families::{Block, Blocks, Mesh, Meshes, Solve};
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

#[derive(WorthSchema)]
#[worth(entity = "desk.rendering")]
pub struct Rendering {
    pub pages: u32,
}

#[derive(WorthQuery)]
#[worth(query = "desk.renderings", from = Rendering, ability = Read, order_by(pages))]
pub struct Renderings;

#[derive(WorthAction)]
#[worth(action = "desk.request", writes(JobRun), effect = external)]
pub struct Request {}

#[derive(WorthAction)]
#[worth(action = "desk.attach", writes(Rendering, Mesh, Block, JobRun))]
pub struct Attach {}

#[derive(WorthAction)]
#[worth(action = "desk.attach_staged", basis = reviewed, writes(Rendering, JobRun))]
pub struct StageAttach {}

worth_program! {
    pub struct Desk;
    name: "desk",
    version: 1,
    entities: [Rendering, Mesh, Block],
    records: [JobRun],
    queries: [Renderings, Meshes, Blocks],
    actions: [Request, Attach, StageAttach],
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

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(namespace = "desk.render_input")]
pub struct RenderInput {
    pub quote: u64,
}

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(namespace = "desk.render_output")]
pub struct RenderOutput {
    pub pages: u32,
}

pub struct Render;

impl WorthJob for Render {
    const MAX_BLOB_CHUNK_BYTES: usize = 1024;
    const DESTINATION: u64 = 0x5044_4601;
    const OPERATION: u64 = 1;
    const PURPOSE: PurposeId = PurposeId::new(7);
    const ADMISSION: AdmissionMode = AdmissionMode::Direct;
    type Input = RenderInput;
    type Output = RenderOutput;
    type Admit = Attach;
}

/// A rendering whose result is quarantined.
pub struct Staged;

impl WorthJob for Staged {
    const DESTINATION: u64 = 0x5044_4602;
    const OPERATION: u64 = 1;
    const PURPOSE: PurposeId = PurposeId::new(7);
    const ADMISSION: AdmissionMode = AdmissionMode::StagingBranch(INTAKE);
    type Input = RenderInput;
    type Output = RenderOutput;
    type Admit = StageAttach;
}

pub fn attach<A: worth_query_decl::Writes<Rendering>>(
    d: &mut Draft<'_, Desk, A>,
    output: &RenderOutput,
) -> Result<(), Error> {
    d.in_scope(SCOPE).insert(Rendering {
        pages: output.pages,
    })?;
    Ok(())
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
