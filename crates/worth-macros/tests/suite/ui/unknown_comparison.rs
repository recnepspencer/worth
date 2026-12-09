#[derive(worth_macros::WorthQuery)]
#[worth(query = "acme.large", from = Order, public)]
pub struct Large {
    #[worth(on = quantity, cmp = "=~")]
    pub at_least: u32,
}

fn main() {}
