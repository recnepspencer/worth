use worth_query_decl::WorthProgram;
use worth_query_host::{MergeResolutions, MergeReview};

fn cross<A: WorthProgram, B: WorthProgram>(a: &MergeResolutions<A>, b: &MergeReview<B>) {
    let _ = b.with_candidate(a, |_| Ok(()));
    let _ = b.carry(b, a);
}

fn main() {}
