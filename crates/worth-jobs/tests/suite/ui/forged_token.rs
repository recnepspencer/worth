//! A lease token is only what `JobHost::verify` returns: nothing builds
//! one from a job id and integers.
use worth_jobs::{JobId, JobLeaseToken};

fn forge(job: JobId) -> JobLeaseToken {
    JobLeaseToken {
        home: worth_query_host::HomeId::from_bytes([0;16]),
        origin: worth_query_host::MAIN,
        effect: 1,
        generation: 1,
        job,
        family: None,
    }
}

fn main() {
    let _ = forge;
}
