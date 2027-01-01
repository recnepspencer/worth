use worth_query_host::{read, Answer, Reads};

#[worth_query_decl::entity(name = "shop.item")]
pub struct Item {
    pub amount: i64,
}

#[read(name = "shop.amount")]
pub fn amount(r: &Reads) -> Answer<i64> {
    r.total(Item::AMOUNT)
}

fn main() {}
