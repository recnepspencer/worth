#[derive(worth_macros::WorthAction)]
#[worth(action = "acme.pay", writes(Invoice), fresh_auth(max_age_secs = 60, single_use, max_age_secs = 600))]
pub struct Pay {
    pub invoice: u64,
}

fn main() {}
