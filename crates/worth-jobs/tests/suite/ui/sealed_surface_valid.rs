//! Positive control for the sealed-surface compile-fail suite: valid
//! verification, declared admission, and public plugin-session use check
//! cleanly through the same compiler invocation.
use worth_jobs::{
    AdmissionMode, Error, JobDispatch, JobHost, JobRun, PluginSession, SignedJobLease,
    WorthJob,
};
use worth_query_decl::{
    worth_program, BranchAuthorization, RebacPolicy, WorthAction, WorthBinaryValue,
};
use worth_query_host::{Draft, PurposeId};

#[derive(WorthAction)]
#[worth(action = "ui.attach", writes(JobRun, Artifact, Answer, Page))]
pub struct Attach {}

worth_program! {
    pub struct Desk;
    name: "ui.desk",
    version: 1,
    entities: [Artifact, Answer, Page],
    records: [JobRun],
    actions: [Attach],
    effects: [JobDispatch<Render>],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[derive(Clone, WorthBinaryValue)]
#[worth(namespace = "ui.pages")]
pub struct Pages {
    pub pages: u32,
}

pub struct Render;

impl WorthJob for Render {
    const DESTINATION: u64 = 1;
    const OPERATION: u64 = 1;
    const PURPOSE: PurposeId = PurposeId::new(1);
    const ADMISSION: AdmissionMode = AdmissionMode::Direct;
    type Input = Pages;
    type Output = Pages;
    type Admit = Attach;
}

fn attach(_: &mut Draft<'_, Desk, Attach>, _: &Pages) -> Result<(), Error> {
    Ok(())
}

fn admit(jobs: &JobHost<Desk>, lease: SignedJobLease) -> Result<(), Error> {
    let token = jobs.verify(&lease)?;
    jobs.complete_job::<Render>(token, &Pages { pages: 1 }, |d,o,_| attach(d,o))?;
    Ok(())
}

fn use_plugin(session: &PluginSession<Desk>) {
    let _ = session.pin();
}

fn main() {
    let _ = (admit, use_plugin);
}

#[derive(worth_query_decl::WorthSchema)]
#[worth(entity = "ui.artifact")]
pub struct Artifact {
    pub data: Option<worth_query_decl::BlobField<Pages>>,
}

fn verified(manifest: &worth_jobs::VerifiedPluginManifest) {
    let _ = manifest.sections();
}

fn leased(d: &mut Draft<'_, Desk, Attach>, id: worth_query_decl::EntityRef<Artifact>,
          tickets: &worth_jobs::JobBlobs, blob: worth_jobs::JobBlob) -> Result<(), Error> {
    Ok(d.attach_blob(id, Artifact::DATA, tickets.resolve(blob)?)?)
}

#[derive(worth_query_decl::WorthSchema)]
#[worth(entity = "ui.answer", family = Page)]
pub struct Answer {
    pub manifest: worth_jobs::FamilyManifest,
    pub active: bool,
}

#[derive(worth_query_decl::WorthSchema)]
#[worth(entity = "ui.page", part_of = Answer, key(section, page))]
pub struct Page {
    pub owner: worth_query_decl::EntityRef<Answer>,
    pub section: u32,
    pub page: u32,
    #[worth(payload)]
    pub body: worth_query_decl::BlobField<u64>,
}

fn payload(pin: &worth_query_host::PinnedSnapshot<Desk>, answer: worth_query_decl::EntityRef<Answer>) -> Result<u64, Error> {
    use worth_jobs::ReadPin;
    pin.part::<Page>(answer, (0, 1))
}
