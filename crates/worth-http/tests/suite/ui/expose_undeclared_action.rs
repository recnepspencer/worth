use worth_query_decl::{worth_program, BranchAuthorization, RebacPolicy};

#[worth_query_decl::entity(name = "app.item")]
pub struct Item {
    pub count: u32,
}

#[worth_query_host::action(name = "app.order", writes(Item))]
pub fn order(
    _draft: &mut worth_query_host::Draft<'_, App, Order>,
) -> Result<(), worth_query_host::Error> {
    Ok(())
}

worth_program! {
    pub struct App;
    name: "app",
    declare: [Item],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    expose Desk at "/v1" {
        act Order => "items",
    }
}
fn main() {}
