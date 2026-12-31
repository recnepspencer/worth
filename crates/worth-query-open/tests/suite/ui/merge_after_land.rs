use worth_query_decl::WorthProgram;
use worth_query_host::ConflictReview;

fn reused<P: WorthProgram>(review: ConflictReview<P>) {
    let _ = review.commit(None, None);
    let _ = review.digest();
}

fn main() {}
