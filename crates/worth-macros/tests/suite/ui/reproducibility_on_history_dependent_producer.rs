#[derive(worth_macros::WorthProducer)]
#[worth(name = "acme.running_total", evaluation = history_dependent, output = u64,
        reads(Order::QUANTITY), reproducibility = observational)]
pub struct RunningTotal;

fn main() {}
