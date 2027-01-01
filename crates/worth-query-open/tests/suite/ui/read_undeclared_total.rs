use worth_query_host::{read, Answer, Reads};

#[worth_query_decl::entity(name = "shop.item")]
pub struct Item {
    pub amount: i64,
}

worth_query_decl::worth_program! {
    pub struct Shop;
    name:"shop",
    declare:[Item, Amount],
    authorization:worth_query_decl::BranchAuthorization::all_from(worth_query_decl::RebacPolicy::new()),
}
#[read(program = Shop,name = "shop.amount")]
pub fn amount(r: &Reads) -> Answer<i64> {
    r.total(Item::AMOUNT)
}

fn main() {}
