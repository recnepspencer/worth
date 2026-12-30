#[derive(worth_macros::WorthProducer)]
#[worth(producer = "ledger.balance", subject = Entry, output = u64, reads(Entry::POSITION),
        rank = Entry::POSITION, owner = Entry::ACCOUNT, footprint = global(""))]
pub struct Balance;

fn main() {}
