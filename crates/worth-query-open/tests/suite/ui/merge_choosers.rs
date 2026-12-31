use worth_query_decl::WorthProgram;
use worth_query_host::{MergeConflict, MergeReview, Side};

fn forge<P: WorthProgram>(r: &mut MergeReview<P>, c: &MergeConflict) {
    let _ = MergeReview::<P>::default();
    r.choose(c, Side::Source);
    r.choose_aspect();
    r.choose_key();
    r.merged_with();
    r.choose_field();
    c.row_key();
}

fn main() {}
