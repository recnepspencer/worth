use worth_query_decl::lowering::WorthRecipe;
use worth_query_host::JobTicket;

fn duplicate<P, Q: WorthRecipe>(ticket: JobTicket<P, Q>) {
    let _ = ticket.clone();
}
fn main() {}
