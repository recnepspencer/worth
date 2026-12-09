#[derive(worth_macros::WorthSchema)]
#[worth(entity = "acme.order", entity = "acme.purchase")]
pub struct Order {
    pub quantity: u32,
}

fn main() {}
