use worth_query_decl::WorthProgram;
use worth_query_host::{MergeReview, Session};

fn reused<P: WorthProgram>(s: &Session<P>, review: MergeReview<P>) {
    let _ = s.branches().land(review, None);
    let _ = review.digest();
}

fn main() {}
