#[derive(worth_macros::WorthProducer)]
#[worth(producer = "ledger.balance", subject = Entry, output = u64, reads(Entry::POSITION),
        rank = Entry::POSITION, owner = Entry::ACCOUNT, stage = 1)]
pub struct Balance;

fn main() {}
