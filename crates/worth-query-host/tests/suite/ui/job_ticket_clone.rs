use worth_query_host::{JobEnd, JobTicket, LatestJob, Tick};

fn finish(jobs: &mut LatestJob<u8,u8>, ticket: JobTicket) {
    jobs.finish(Tick::new(0), ticket.clone(), JobEnd::Answered(1)).unwrap();
}
fn main() {}
