use worth_query_decl::WorthSchema;

#[derive(WorthSchema)]
#[worth(entity = "acme.order", view = "Row")]
pub struct Order {
    pub quantity: u32,
}

#[derive(WorthSchema)]
#[worth(entity = "acme.invoice", view = "Row")]
pub struct Invoice {
    pub total: u32,
}

fn main() {}
