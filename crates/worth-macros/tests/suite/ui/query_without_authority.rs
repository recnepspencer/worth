#[derive(worth_macros::WorthQuery)]
#[worth(name = "acme.orders_of", from = Order)]
pub struct OrdersOf {
    pub customer: u64,
}

fn main() {}
