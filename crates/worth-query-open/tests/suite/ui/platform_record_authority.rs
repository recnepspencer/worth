use worth_query_decl::{lowering::PlatformRecord, WorthRecord};
use worth_query_decl::lowering::{WorthRecord};

#[derive(WorthRecord)]
#[worth(name = "worth.jobs.run", key(job), access = "owned")]
pub struct Impostor {
    job: u64,
}

impl PlatformRecord for Impostor {}

fn main() {}
