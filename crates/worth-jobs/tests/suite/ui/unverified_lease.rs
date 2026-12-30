//! A completion takes a verified token, never the bytes a worker sent.
#[path = "sealed_surface_valid.rs"]
mod valid;

use valid::{Desk, Tally};
use worth_jobs::{JobHost, SignedJobLease};

fn admit(jobs: &JobHost<Desk>, lease: SignedJobLease) {
    let _ = jobs.complete::<Tally>(lease, &7);
}

fn main() {}
