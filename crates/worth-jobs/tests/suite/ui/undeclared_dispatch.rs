//! A draft dispatches only a kind its program declares, and completes one
//! only with the value its question asks for.
#[path = "sealed_surface_valid.rs"]
mod valid;

use valid::{Ask, Count, Desk, Pages, Tally};
use worth_jobs::{AdmissionMode, JobHost, JobLeaseToken, JobOptions, WorthJob};
use worth_query_decl::PurposeId;
use worth_query_host::{Asked, Draft};

struct Stray;

impl WorthJob for Stray {
    const DESTINATION: u64 = 1;
    const OPERATION: u64 = 5;
    const PURPOSE: PurposeId = PurposeId::new(1);
    const ADMISSION: AdmissionMode = AdmissionMode::Direct;
    type Answer = Count;
}

fn stray(jobs: &JobHost<Desk>,d: &mut Draft<'_, Desk, Ask>, asked: &Asked<Count>, options: JobOptions) {
    let _ = jobs.dispatch::<Stray>(d, asked, options);
}

fn swapped(jobs: &JobHost<Desk>, token: JobLeaseToken) {
    let _ = jobs.complete::<Tally>(token, &Pages { pages: 1 });
}

fn main() {}
