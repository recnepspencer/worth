use worth_query_decl::{worth_program, BranchAuthorization, EntityRef, RebacPolicy};
use worth_query_host::{Draft, Error};

#[worth_query_decl::entity(name = "stock.item", key(number))]
pub struct Item {
    pub number: u64,
}

#[worth_query_host::action(name = "stock.receive", prepared = u64, writes(Item))]
pub fn receive(draft: &mut Draft<'_, Stock, Receive>, ticket: &u64) -> Result<EntityRef<Item>, Error> {
    draft.insert(Item { number: *ticket })
}

worth_program! {
    pub struct Stock;
    name: "stock",
    version: 1,
    declare: [Item, Receive, Restock],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[worth_query_host::action(name = "stock.restock", writes(Item))]
pub fn restock(draft: &mut Draft<'_, Stock, Restock>) -> Result<EntityRef<Item>, Error> {
    draft.subaction_prepared(Receive {}, &7)
}

fn main() {}
