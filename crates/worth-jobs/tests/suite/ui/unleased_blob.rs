#[path = "sealed_surface_valid.rs"]
mod valid;

use valid::{Artifact, Attach, Desk};
use worth_jobs::{JobBlob, JobBlobs};
use worth_query_decl::EntityRef;
use worth_query_host::Draft;

fn attach_without_admission(d: &mut Draft<'_, Desk, Attach>, id: EntityRef<Artifact>, blob: JobBlob) {
    let _ = d.attach_blob(id, Artifact::DATA, blob);
    let _ = JobBlobs { uploads: Vec::new() };
}

fn main() {}
