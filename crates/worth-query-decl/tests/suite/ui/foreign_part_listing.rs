use part_model::{Body, Model};
use worth_query_decl::{worth_program, BranchAuthorization, __macro::ListedIn, __macro::Place, RebacPolicy};
use worth_query_decl::lowering::{Declares, Entity};

worth_program! {
    pub struct Empty;
    name: "cad.app",
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

// A correct place in Model cannot confer authority on an unrelated program.
impl ListedIn<Empty, Entity> for Body {
    type Part = Model;
    type At = Place<0, 0, 0>;
}

fn main() {
    fn needs<P: Declares<Entity, Body>>() {}
    needs::<Empty>();
}
