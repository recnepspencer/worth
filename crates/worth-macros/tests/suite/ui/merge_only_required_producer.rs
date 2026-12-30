#[derive(worth_macros::WorthProducer)]
#[worth(producer = "acme.merge_report", evaluation = merge_only, output = u64, reads(Order::QUANTITY), required)]
pub struct MergeReport;

fn main() {}
