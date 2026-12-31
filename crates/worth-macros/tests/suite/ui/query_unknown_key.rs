#[derive(worth_macros::WorthQuery)]
#[worth(name = "acme.q", from = Account, public, extra = 1)]
pub struct ExtraKey {}

#[derive(worth_macros::WorthQuery)]
#[worth(name = "acme.q2", from = Account, public, filter_profile = "bad")]
pub struct BadProfile {}

fn main() {}
