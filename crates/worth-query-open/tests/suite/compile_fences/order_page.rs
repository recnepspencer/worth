use worth_query_decl::{entity, Ref};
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
    pub quote: Ref<DealerQuote>,
}

#[read(name = "shop.order_page")]
pub fn order_page(r: &Reads, order: Ref<PurchaseOrder>) -> Answer<(u64, i64, Disclosed<i64>)> {
    let po = r.at(order);
    let copy = po;
    Ok((po.number()?, copy.quote()?.fx_micros()?, po.budget_cents().disclosed()?))
}

fn main() {}
