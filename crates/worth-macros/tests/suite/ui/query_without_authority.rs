#[derive(worth_macros::WorthQuery)]
#[worth(query = "acme.orders_of", from = Order)]
pub struct OrdersOf {
    pub customer: u64,
}

fn main() {}
