//! A job is told of to a viewer, never to whoever holds its id.
#[path = "sealed_surface_valid.rs"]
mod valid;

use worth_jobs::{JobHost, JobId};

fn peek(jobs: &JobHost<valid::Desk>, job: JobId) {
    let _ = jobs.status(job);
}

fn main() {}
