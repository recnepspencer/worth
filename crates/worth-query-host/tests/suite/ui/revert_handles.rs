use worth_query_decl::WorthProgram;
use worth_query_host::{InspectedRevert, RevertReview, Session, MAIN};

fn uninspected<P: WorthProgram>(s: &Session<P>, r: RevertReview<P>) {
    let _ = s.branches().land_revert(r);
}
fn wrong_operation<P: WorthProgram>(s: &Session<P>, r: RevertReview<P>) {
    let _ = s.branches().merge_branch(MAIN, Some(&r), None, None);
}
fn escape<P: WorthProgram>(r: &RevertReview<P>) {
    let _ = r.inspect_sides(|_, selected, _| Ok(selected));
}
fn twice<P: WorthProgram>(s: &Session<P>, shown: InspectedRevert<P>) {
    let _ = s.branches().land_revert(shown);
    let _ = s.branches().land_revert(shown);
}

fn main() {}
