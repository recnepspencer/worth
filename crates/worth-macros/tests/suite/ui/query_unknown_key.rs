#[worth_macros::listing(name = "acme.q", from = Account, public, extra = 1)]
pub struct ExtraKey {}

#[worth_macros::listing(name = "acme.q2", from = Account, public, filter_profile = "bad")]
pub struct BadProfile {}

fn main() {}
