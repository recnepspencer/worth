//! A job admits only through an action its program declares.
use worth_jobs::{AdmissionMode, Error, JobDispatch, JobHost, JobRun, SettleJob, SignedJobLease, WorthJob};
use worth_query_decl::{
    worth_program, BranchAuthorization, Declares, Effect, RebacPolicy, WorthAction, WorthBinaryValue,
};
use worth_query_host::PurposeId;

#[derive(WorthAction)]
#[worth(action = "ui.attach", writes(JobRun))]
pub struct Attach {}

#[derive(WorthAction)]
#[worth(action = "ui.stray", writes(JobRun))]
pub struct Stray {}

worth_program! {
    pub struct Desk;
    name: "ui.desk",
    version: 1,
    records: [JobRun],
    actions: [Attach, SettleJob],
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
    type Admit = Stray;
}

impl Declares<Effect, JobDispatch<Render>> for Desk {}

fn admit(jobs: &JobHost<Desk>, lease: SignedJobLease) -> Result<(), Error> {
    let token = jobs.verify(&lease)?;
    jobs.complete_job::<Render>(token, &Pages { pages: 1 }, |_, _| Ok(()))?;
    Ok(())
}

fn main() {
    let _ = (admit, Attach {});
}
