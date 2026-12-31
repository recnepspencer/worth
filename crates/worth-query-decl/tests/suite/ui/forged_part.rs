use part_model::Model;
use worth_query_decl::{worth_program, BranchAuthorization, __macro::PartAt, __macro::Place, RebacPolicy};
use worth_query_decl::lowering::{Contains};

worth_program! {
    pub struct Empty;
    name: "cad.app",
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

impl PartAt<Model> for Empty {
    type At = Place<0, 0, 0>;
}

fn main() {
    fn needs<P: Contains<Model>>() {}
    needs::<Empty>();
}
