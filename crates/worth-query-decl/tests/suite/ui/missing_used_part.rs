use part_assembly::Assembly;
use worth_query_decl::{worth_program, BranchAuthorization, RebacPolicy};

worth_program! {
    pub struct Cad;
    name: "cad.app",
    parts: [Assembly],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn main() {}
