use worth_query_decl::{entity, EntityRef};
use worth_query_host::{read, Answer, Disclosed, Reads};

#[entity(name = "shop.quote")]
pub struct DealerQuote {
    pub fx_micros: i64,
}

#[entity(name = "shop.order")]
pub struct PurchaseOrder {
    pub number: u64,
    pub budget_cents: i64,
    #[worth(fk(name = "shop.order_quote", on_delete = block))]
    pub quote: EntityRef<DealerQuote>,
}

worth_query_decl::worth_program! {
    pub struct Shop;
    name:"shop",
    declare:[DealerQuote,PurchaseOrder,OrderPage],
    authorization:worth_query_decl::BranchAuthorization::all_from(worth_query_decl::RebacPolicy::new()),
}
#[read(program = Shop,name = "shop.order_page")]
pub fn order_page(r: &Reads, order: EntityRef<PurchaseOrder>) -> Answer<(u64, i64, Disclosed<i64>)> {
    let po = r.at(order);
    let copy = po;
    Ok((po.number()?, copy.quote()?.fx_micros()?, po.budget_cents().disclosed()?))
}

fn main() {}
