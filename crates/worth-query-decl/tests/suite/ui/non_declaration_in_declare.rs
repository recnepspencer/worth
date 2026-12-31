use worth_query_decl::*;

struct PlainStruct;

worth_program! {
    struct Desk;
    name: "desk",
    declare: [PlainStruct],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn main() {}
