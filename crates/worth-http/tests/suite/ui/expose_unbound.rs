mod program;
use program::{Item, Stock};
use worth_query_decl::{worth_program, BranchAuthorization, RebacPolicy};

worth_program! {
    struct App;
    name: "app",
    declare: [Item, Stock],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    expose Desk at "/v1" {
        read Stock => "items/{missing}",
    }
}
fn main() {}
