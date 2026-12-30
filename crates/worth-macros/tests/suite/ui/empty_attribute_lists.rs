// Every list key declares something: `key()` is refused instead of
// compiling as a silent no-op.

#[derive(worth_macros::WorthQuery)]
#[worth(query = "acme.orders_of", from = Order, public, order_by())]
pub struct OrdersOf {
    pub customer: u64,
}

#[derive(worth_macros::WorthProducer)]
#[worth(producer = "acme.order_total", evaluation = fresh, output = u64,
        reads(Order::QUANTITY), includes())]
pub struct OrderTotal;

#[derive(worth_macros::WorthProducer)]
#[worth(producer = "acme.order_count", evaluation = fresh, output = u64, reads())]
pub struct OrderCount;

#[derive(worth_macros::WorthSchema)]
#[worth(entity = "acme.door", one_of())]
pub struct Door {
    pub number: u32,
}

#[derive(worth_macros::WorthSchema)]
#[worth(entity = "acme.badge", unique())]
pub struct Badge {
    pub number: u32,
}

#[derive(worth_macros::WorthAction)]
#[worth(action = "acme.pay", writes())]
pub struct Pay {
    pub invoice: u64,
}

#[derive(worth_macros::WorthManagedIndex)]
#[worth(index = "acme.by_weight", on = Crate, ordered())]
pub struct ByWeight;

fn main() {}
