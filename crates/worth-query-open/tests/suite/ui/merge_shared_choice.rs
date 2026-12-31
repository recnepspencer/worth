use worth_query_decl::WorthProgram;
use worth_query_host::{Conflict, ConflictReview, Side};

fn shared<P: WorthProgram>(review: &ConflictReview<P>, conflict: &Conflict) {
    let _ = review.resolve(conflict, Side::Target);
}

fn main() {}
