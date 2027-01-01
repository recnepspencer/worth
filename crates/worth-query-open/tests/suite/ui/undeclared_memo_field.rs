use worth_query_decl::{WorthEntity};
use worth_query_decl::lowering::{WorthEntity};

#[derive(WorthEntity)]
#[worth(name = "stock.item")]
pub struct Item { pub sku: u64 }

#[derive(WorthEntity)]
#[worth(name = "stock.order")]
pub struct Order { pub sku: u64 }

#[derive(worth_query_decl::WorthProducer)]
#[worth(name = "stock.codes", subject = Item, output = u64, reads(Item::SKU), memo(Order::SKU))]
pub struct Codes;

fn main() {}
