use worth_query_decl::{WorthProducer, WorthEntity};
use worth_query_decl::lowering::{WorthProducer, WorthEntity};

#[derive(WorthEntity)]
#[worth(name = "acme.order")]
pub struct Order {
    pub quantity: u32,
}

#[derive(WorthProducer)]
#[worth(name = "acme.running_total", evaluation = history_dependent, output = u64, memo(Order::QUANTITY), reads(Order::QUANTITY))]
pub struct RunningTotal;

fn main() {}
