use worth_query_decl::WorthProgram;
use worth_query_host::{FieldConflict, MergeReview, Side};

fn shared<P: WorthProgram>(review: &MergeReview<P>, conflict: &FieldConflict) {
    let _ = review.choose(conflict, Side::Target);
}

fn main() {}
