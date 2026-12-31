use worth_query_decl::{WorthEntity};
use worth_query_decl::lowering::{WorthEntity};

#[derive(WorthEntity)]
#[worth(name = "stock.item")]
pub struct Item { pub sku: u64 }

#[derive(WorthEntity)]
#[worth(name = "stock.order")]
pub struct Order { pub sku: u64 }

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "stock.codes", question = worth_query_decl::EntityRef<Item>, output = u64, memo(Order::SKU), reads(Item::SKU))]
pub struct Codes;

fn main() {}
