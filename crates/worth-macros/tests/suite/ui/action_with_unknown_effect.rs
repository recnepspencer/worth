#[derive(worth_macros::WorthAction)]
#[worth(action = "acme.pay", writes(Invoice), effect = remote)]
pub struct Pay {
    pub invoice: u64,
}

fn main() {}
