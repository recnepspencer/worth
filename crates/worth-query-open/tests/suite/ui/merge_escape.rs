use worth_query_decl::WorthProgram;
use worth_query_host::ConflictReview;

fn escape<P: WorthProgram>(r: &ConflictReview<P>) {
    let _ = r.with_candidate(|preview| Ok(preview));
}

fn main() {}
