use worth_query_decl::WorthProgram;
use worth_query_host::{MergeConflict, MergeResolutions, Side};

fn forge<P: WorthProgram>(r: &mut MergeResolutions<P>, c: &MergeConflict) {
    let _ = MergeResolutions::<P>::default();
    r.choose(c, Side::Source);
    r.choose_aspect();
    r.choose_key();
    r.merged_with();
    r.choose_field();
    c.row_key();
}

fn main() {}
