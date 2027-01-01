use worth_query_decl::worth_program;

worth_program! {
    struct App;
    name: "app",
    declare: [Item, Stock],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    expose Desk at "/v1" {
        read Stock => "items", act Order => "items",
    }
}
fn main() {}
