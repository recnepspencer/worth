// Every list key declares something: `key()` is refused instead of
// compiling as a silent no-op.

#[derive(worth_macros::WorthQuery)]
#[worth(name = "acme.orders_of", from = Order, public, order_by())]
pub struct OrdersOf {
    pub customer: u64,
}

#[derive(worth_macros::WorthRecipe)]
#[worth(name = "acme.order_total", question = worth_query_decl::EntityRef<Order>, output = u64,
        reads(Order::QUANTITY), includes())]
pub struct OrderTotal;

#[derive(worth_macros::WorthRecipe)]
#[worth(name = "acme.order_count", question = worth_query_decl::EntityRef<Order>, output = u64, reads())]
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

#[derive(worth_macros::WorthManagedIndex)]
#[worth(name = "acme.by_weight", on = Crate, ordered())]
pub struct ByWeight;

fn main() {}
