#[derive(worth_macros::WorthProducer)]
#[worth(producer = "ledger.balance", subject = Entry, output = u64, reads(Entry::POSITION),
        footprint = Source)]
pub struct Balance;

fn main() {}
