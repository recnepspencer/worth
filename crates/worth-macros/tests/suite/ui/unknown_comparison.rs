#[worth_macros::listing(name = "acme.large", from = Order, public)]
pub struct Large {
    #[worth(on = quantity, cmp = "=~")]
    pub at_least: u32,
}

fn main() {}
