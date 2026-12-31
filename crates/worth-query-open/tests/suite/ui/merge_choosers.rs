use worth_query_decl::WorthProgram;
use worth_query_host::{Conflict, ConflictReview};

fn forge<P: WorthProgram>(r: &mut ConflictReview<P>, c: &Conflict) {
    let _ = ConflictReview::<P>::default();
    r.choose_aspect();
    r.choose_key();
    r.merged_with();
    r.choose_field();
    c.row_key();
}

fn main() {}
