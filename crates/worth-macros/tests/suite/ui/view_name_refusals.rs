#[derive(worth_macros::WorthEntity)]
#[worth(name = "acme.order", view = "")]
pub struct Order {
    pub quantity: u32,
}

#[derive(worth_macros::WorthEntity)]
#[worth(name = "acme.invoice", view = "Invoice Row")]
pub struct Invoice {
    pub total: u32,
}

#[derive(worth_macros::WorthEntity)]
#[worth(name = "acme.ledger", view = "Ledger")]
pub struct Ledger {
    pub balance: u32,
}

#[derive(worth_macros::WorthEntity)]
#[worth(name = "acme.spaced", view = " SpacedRow ")]
pub struct Spaced {
    pub width: u32,
}

#[derive(worth_macros::WorthEntity)]
#[worth(name = "acme.noted", view = "NotedRow // the row")]
pub struct Noted {
    pub width: u32,
}

#[derive(worth_macros::WorthEntity)]
#[worth(name = "acme.raw", view = "r#RawRow")]
pub struct Raw {
    pub width: u32,
}

fn main() {}
