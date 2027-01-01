// Every list key declares something: `key()` is refused instead of
// compiling as a silent no-op.

#[worth_macros::listing(name = "acme.orders_of", from = Order, public, order_by())]
pub struct OrdersOf {
    pub customer: u64,
}

#[worth_macros::question(name = "acme.order_total", question = worth_query_decl::EntityRef<Order>, output = u64,
        includes())]
pub struct OrderTotal;

#[worth_macros::question(name = "acme.order_count", question = worth_query_decl::EntityRef<Order>, output = u64,)]
pub struct OrderCount;

#[derive(worth_macros::WorthEntity)]
#[worth(name = "acme.door", one_of())]
pub struct Door {
    pub number: u32,
}

#[derive(worth_macros::WorthEntity)]
#[worth(name = "acme.badge", unique())]
pub struct Badge {
    pub number: u32,
}

#[derive(worth_macros::WorthAction)]
#[worth(name = "acme.pay", writes())]
pub struct Pay {
    pub invoice: u64,
}

#[derive(worth_macros::WorthIndex)]
#[worth(name = "acme.by_weight", on = Crate, ordered())]
pub struct ByWeight;

fn main() {}
