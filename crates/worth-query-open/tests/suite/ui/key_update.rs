use worth_query_decl::{worth_program, BranchAuthorization, EntityRef, RebacPolicy};
use worth_query_host::{Draft, Error};

#[worth_query_decl::entity(name = "stock.item", key(number))]
pub struct Item {
    pub number: u64,
}

#[worth_query_host::action(name = "stock.change", writes(Item::NUMBER))]
pub fn change(draft: &mut Draft<'_, Stock, Change>, item: EntityRef<Item>) -> Result<(), Error> {
    draft.set(item, Item::NUMBER, 2)
}

worth_program! {
    pub struct Stock;
    name: "stock",
    version: 1,
    declare: [Item, Change],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn main() {}
