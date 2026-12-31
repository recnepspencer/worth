use worth_query_decl::{PlatformRecord, WorthRecord};

#[derive(WorthRecord)]
#[worth(record = "worth.jobs.run", key(job), access = "owned")]
pub struct Impostor {
    job: u64,
}

impl PlatformRecord for Impostor {}

fn main() {}
