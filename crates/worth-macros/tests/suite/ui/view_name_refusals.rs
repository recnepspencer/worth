#[derive(worth_macros::WorthSchema)]
#[worth(entity = "acme.order", view = "")]
pub struct Order {
    pub quantity: u32,
}

#[derive(worth_macros::WorthSchema)]
#[worth(entity = "acme.invoice", view = "Invoice Row")]
pub struct Invoice {
    pub total: u32,
}

#[derive(worth_macros::WorthSchema)]
#[worth(entity = "acme.ledger", view = "Ledger")]
pub struct Ledger {
    pub balance: u32,
}

fn main() {}
