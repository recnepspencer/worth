use worth_query_decl::{WorthProducer, WorthEntity};
use worth_query_decl::lowering::{WorthProducer, WorthEntity};

#[derive(WorthEntity)]
#[worth(name = "acme.order")]
pub struct Order {
    pub quantity: u32,
}

#[derive(WorthProducer)]
#[worth(name = "acme.order_count", output = u64, reads(Order::QUANTITY))]
pub struct OrderCount;

fn main() {}
