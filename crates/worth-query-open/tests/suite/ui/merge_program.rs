use worth_query_decl::WorthProgram;
use worth_query_host::ConflictReview;
use worth_query_ops::OpsConflictReviewExt;

fn cross<A: WorthProgram, B: WorthProgram>(a: &ConflictReview<A>, b: &mut ConflictReview<B>) {
    let _ = b.carry_merge(a);
}

fn main() {}
