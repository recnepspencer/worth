use worth_query_decl::WorthEntity;

#[derive(WorthEntity)]
#[worth(name = "acme.order", view = "Row")]
pub struct Order {
    pub quantity: u32,
}

#[derive(WorthEntity)]
#[worth(name = "acme.invoice", view = "Row")]
pub struct Invoice {
    pub total: u32,
}

fn main() {}
