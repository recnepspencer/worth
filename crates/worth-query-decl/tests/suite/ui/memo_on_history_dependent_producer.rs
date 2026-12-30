use worth_query_decl::{WorthProducer, WorthSchema};

#[derive(WorthSchema)]
#[worth(entity = "acme.order")]
pub struct Order {
    pub quantity: u32,
}

#[derive(WorthProducer)]
#[worth(producer = "acme.running_total", evaluation = history_dependent, output = u64, memo(Order::QUANTITY), reads(Order::QUANTITY))]
pub struct RunningTotal;

fn main() {}
