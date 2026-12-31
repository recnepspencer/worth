//! Positive control for the sealed-surface compile-fail suite: one question
//! answered by a job, by a job in parts and by a person, each through its
//! own door, checks cleanly through the same compiler invocation.
use worth_jobs::{
    AdmissionMode, Error, FamilyLimits, JobBlob, JobDispatch, JobHost, JobId,
    JobLimits, JobOptions, JobRun, JobStatus, Parts, PluginSession, SignedJobLease, WorthJob,
};
use worth_query_decl::{worth_program, BlobField, BranchAuthorization, EntityRef, EvidenceRef, FamilyAnswer, PartLayout, RebacPolicy, WorthAction, WorthBinaryValue, WorthProducer, WorthSchema, PurposeId};
use worth_query_host::{Confined, Draft, PinnedSnapshot, Session};

/// Asks every question of an artifact.
#[derive(WorthAction)]
#[worth(
    action = "ui.ask",
    writes(Answer, Count, Approval, JobRun),
    effect = external
)]
pub struct Ask {}

/// Edits an artifact, and asks nothing.
#[derive(WorthAction)]
#[worth(action = "ui.attach", writes(Artifact))]
pub struct Attach {}

worth_program! {
    pub struct Desk;
    name: "ui.desk",
    version: 1,
    entities: [Artifact, Answer, Page, Count, Approval],
    records: [JobRun],
    actions: [Ask, Attach],
    producers: [Brief],
    effects: [JobDispatch<Render>, JobDispatch<Tally>],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[derive(Clone, WorthBinaryValue)]
#[worth(namespace = "ui.pages")]
pub struct Pages {
    pub pages: u32,
}

#[derive(WorthSchema)]
#[worth(entity = "ui.artifact")]
pub struct Artifact {
    pub pages: u32,
    pub data: Option<BlobField<Pages>>,
}

#[derive(WorthProducer)]
#[worth(producer = "ui.brief", question = EntityRef<Artifact>, evaluation = fresh, reads(Artifact::PAGES),
        memo(Artifact::PAGES), output = Pages)]
pub struct Brief;

impl Brief {
    fn evaluate(reads: &Confined<'_, Desk, Self>, artifact: &EntityRef<Artifact>) -> Result<Pages,worth_query_host::Demanded<<Self as worth_query_decl::WorthProducer>::Refusal>> {
        let artifact = *artifact;
        let pages = reads.field(artifact, Artifact::PAGES)?.present();
        Ok(Pages {
            pages: pages.unwrap_or(0),
        })
    }
}

/// A rendering, delivered as pages.
#[derive(WorthSchema)]
#[worth(entity = "ui.answer", answers = Brief)]
pub struct Answer {
    pub artifact: EntityRef<Artifact>,
    #[worth(evidence)]
    pub asked: EvidenceRef<Brief>,
    #[worth(answer = job)]
    pub pages: Option<Pages>,
}

#[derive(WorthSchema)]
#[worth(entity = "ui.page", part_of = Answer, key(section, page))]
pub struct Page {
    pub owner: EntityRef<Answer>,
    pub section: u32,
    pub page: u32,
    #[worth(payload)]
    pub body: BlobField<u64>,
}

impl FamilyAnswer for Answer {
    type Part = Page;
    fn layout(brief: &Pages) -> Result<Vec<PartLayout<Page>>, worth_query_decl::Error> {
        Ok((0..brief.pages).map(|page| ((0, page), ())).collect())
    }
}

#[derive(WorthSchema)]
#[worth(entity = "ui.count", answers = Brief)]
pub struct Count {
    pub artifact: EntityRef<Artifact>,
    #[worth(evidence)]
    pub asked: EvidenceRef<Brief>,
    #[worth(answer = job)]
    pub words: Option<u64>,
}

#[derive(WorthSchema)]
#[worth(entity = "ui.approval", answers = Brief)]
pub struct Approval {
    pub artifact: EntityRef<Artifact>,
    #[worth(evidence)]
    pub asked: EvidenceRef<Brief>,
    #[worth(answer = person)]
    pub approved: Option<bool>,
}

pub struct Render;

impl WorthJob for Render {
    const DESTINATION: u64 = 1;
    const OPERATION: u64 = 1;
    const PURPOSE: PurposeId = PurposeId::new(1);
    const ADMISSION: AdmissionMode = AdmissionMode::Direct;
    const LIMITS: JobLimits = JobLimits {
        family: Some(FamilyLimits {
            max_parts: 8,
            max_part_bytes: 64,
            max_bytes: 512,
        }),
        ..JobLimits::DEFAULT
    };
    type Answer = Answer;
}

pub struct Tally;

impl WorthJob for Tally {
    const DESTINATION: u64 = 1;
    const OPERATION: u64 = 2;
    const PURPOSE: PurposeId = PurposeId::new(1);
    const ADMISSION: AdmissionMode = AdmissionMode::Direct;
    type Answer = Count;
}

pub fn ask(jobs: &JobHost<Desk>,
    d: &mut Draft<'_, Desk, Ask>,
    artifact: EntityRef<Artifact>,
    options: JobOptions,
) -> Result<JobId, Error> {
    d.request_answer::<Approval>(artifact)?;
    let pages = d.request_answer::<Answer>(artifact)?;
    jobs.dispatch::<Render>(d, &pages, options)?;
    let count = d.request_answer::<Count>(artifact)?;
    jobs.dispatch::<Tally>(d, &count, options)
}

fn complete(jobs: &JobHost<Desk>, lease: SignedJobLease) -> Result<(), Error> {
    let token = jobs.verify(&lease)?;
    jobs.complete::<Tally>(token, &7)?;
    Ok(())
}

fn complete_pages(jobs: &JobHost<Desk>, lease: SignedJobLease, page: JobBlob) -> Result<(), Error> {
    let token = jobs.verify(&lease)?;
    jobs.complete_with::<Render>(token, &Pages { pages: 1 }, Parts::new(vec![page]))?;
    Ok(())
}

fn approve(d: &mut Draft<'_, Desk, Ask>, row: EntityRef<Approval>) -> Result<(), Error> {
    Ok(d.answer(row, true)?)
}

fn follow(jobs: &JobHost<Desk>, viewer: &Session<Desk>, job: JobId) -> Result<JobStatus, Error> {
    jobs.status(viewer, job)
}

fn payload(pin: &PinnedSnapshot<Desk>, answer: EntityRef<Answer>) -> Result<u64, Error> {
    use worth_jobs::ReadPin;
    pin.part::<Page>(answer, (0, 1))
}

fn use_plugin(session: &PluginSession<Desk>) {
    let _ = session.pin();
}

fn verified(manifest: &worth_jobs::VerifiedPluginManifest) {
    let _ = manifest.sections();
}

fn main() {
    let _ = (ask, complete, complete_pages, approve, follow, payload);
    let _ = (use_plugin, verified, Brief::evaluate);
}
