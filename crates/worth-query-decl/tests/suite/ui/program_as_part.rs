use worth_query_decl::{worth_program, BranchAuthorization, RebacPolicy};
use worth_query_decl::lowering::{WorthPart};

worth_program! {
    pub struct App;
    name: "example.app",
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

impl WorthPart for App {}

fn main() {}
