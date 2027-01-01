use worth_query_decl::lowering::QuestionSpec;
use worth_query_host::JobTicket;

fn duplicate<P, Q: QuestionSpec>(ticket: JobTicket<P, Q>) {
    let _ = ticket.clone();
}
fn main() {}
