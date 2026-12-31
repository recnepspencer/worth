use worth_query_decl::WorthProgram;
use worth_query_host::MergeReview;

fn cross<A: WorthProgram, B: WorthProgram>(a: &MergeReview<A>, b: &mut MergeReview<B>) {
    let _ = b.carry(a);
}

fn main() {}
