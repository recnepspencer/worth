use worth_query_decl::{WorthProducer, WorthSchema};

#[derive(WorthSchema)]
#[worth(entity = "stock.item")]
pub struct Item { pub sku: u64 }

#[derive(WorthSchema)]
#[worth(entity = "stock.order")]
pub struct Order { pub sku: u64 }

#[derive(WorthProducer)]
#[worth(producer = "stock.codes", evaluation = fresh, output = u64, memo(Order::SKU), reads(Item::SKU))]
pub struct Codes;

fn main() {}
