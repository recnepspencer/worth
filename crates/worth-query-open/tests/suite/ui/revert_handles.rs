use worth_query_decl::WorthProgram;
use worth_query_host::ConflictReview;
use worth_query_ops::OpsConflictReviewExt;

fn escape<P: WorthProgram>(r: &ConflictReview<P>) {
    let _ = r.inspect_revert_sides(|_, selected, _| Ok(selected));
}
fn twice<P: WorthProgram>(shown: ConflictReview<P>) {
    let _ = shown.commit(None, None);
    let _ = shown.commit(None, None);
}

fn main() {}
