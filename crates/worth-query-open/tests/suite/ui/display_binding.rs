use worth_query_decl::lowering::QuestionSpec;
use worth_query_decl::WorthProgram;
use worth_query_host::{DisplayQuestion, JobEnd, JobTicket, Shown};

fn bypass<P: WorthProgram, Q: QuestionSpec, Other: QuestionSpec>(
    q: &mut DisplayQuestion<P, Q>,
    shown: &Shown<P>,
    ticket: JobTicket<P, Other>,
) {
    let _ = q.finish(ticket, JobEnd::Failed);
    let _ = q.want(shown, "key", |_, _, _| Ok(()));
    let _ = q.standing(&shown.pin().commit());
    let _ = shown.view();
}
fn main() {}
