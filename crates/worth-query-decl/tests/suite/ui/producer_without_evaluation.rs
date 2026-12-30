use worth_query_decl::{WorthProducer, WorthSchema};

#[derive(WorthSchema)]
#[worth(entity = "acme.order")]
pub struct Order {
    pub quantity: u32,
}

#[derive(WorthProducer)]
#[worth(producer = "acme.order_count", output = u64, reads(Order::QUANTITY))]
pub struct OrderCount;

fn main() {}
