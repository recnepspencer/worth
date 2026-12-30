use worth_query_host::{DisplayProducer, JobTicket};

fn duplicate<Q: DisplayProducer>(ticket: JobTicket<Q>) {
    let _ = ticket.clone();
}
fn main() {}
