use worth_query_decl::WorthProgram;
use worth_query_host::MergeReview;

fn escape<P: WorthProgram>(r: &MergeReview<P>) {
    let _ = r.with_candidate(&r.resolutions(), |preview| Ok(preview));
}

fn main() {}
