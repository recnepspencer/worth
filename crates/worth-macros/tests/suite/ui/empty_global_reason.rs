#[derive(worth_macros::WorthProducer)]
#[worth(producer = "ledger.balance", evaluation = fresh, output = u64, reads(Entry), required,
        rank = Entry::POSITION, owner = Entry::ACCOUNT, footprint = global(""))]
pub struct Balance;

fn main() {}
