use worth_query_decl::{worth_program, BranchAuthorization, EntityRef, RebacPolicy};
use worth_query_host::{Draft, Error};

#[worth_query_decl::entity(name = "stock.item", key(number))]
pub struct Item {
    pub number: u64,
}

#[worth_query_host::action(name = "stock.receive", once_per = ticket, writes(Item))]
pub fn receive(draft: &mut Draft<'_, Stock, Receive>, ticket: u64) -> Result<EntityRef<Item>, Error> {
    draft.insert(Item { number: ticket })
}

worth_program! {
    pub struct Stock;
    name: "stock",
    version: 1,
    declare: [Item, Receive],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn main() {
    let _: worth_query_host::Batch<Stock> = worth_query_host::batch![Receive { ticket: 1 }];
}
