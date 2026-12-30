use worth_query_host::{DisplayProducer, DisplayQuestion, JobEnd, JobTicket, Shown};

fn bypass<Q: DisplayProducer, Other: DisplayProducer>(
    q: &mut DisplayQuestion<Q>, shown: &Shown<Q::Program>, ticket: JobTicket<Other>,
) {
    let _ = q.finish(ticket, JobEnd::Failed);
    let _ = q.want(shown, "key", |_, _, _| Ok(()));
    let _ = q.standing(&shown.pin().commit());
    let _ = shown.view();
}
fn main() {}
