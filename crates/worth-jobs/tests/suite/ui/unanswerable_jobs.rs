//! A job answers a question that waits for a job: not a plain entity, and
//! not a question put to a person.
#[path = "sealed_surface_valid.rs"]
mod valid;

use valid::{Approval, Artifact};
use worth_jobs::{AdmissionMode, WorthJob};
use worth_query_decl::PurposeId;

struct Plain;

impl WorthJob for Plain {
    const DESTINATION: u64 = 1;
    const OPERATION: u64 = 3;
    const PURPOSE: PurposeId = PurposeId::new(1);
    const ADMISSION: AdmissionMode = AdmissionMode::Direct;
    type Answer = Artifact;
}

struct Impostor;

impl WorthJob for Impostor {
    const DESTINATION: u64 = 1;
    const OPERATION: u64 = 4;
    const PURPOSE: PurposeId = PurposeId::new(1);
    const ADMISSION: AdmissionMode = AdmissionMode::Direct;
    type Answer = Approval;
}

fn main() {}
