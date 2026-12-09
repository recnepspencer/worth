#[derive(worth_macros::WorthSchema)]
#[worth(entity = "acme.order", scope = global)]
pub struct Order {
    pub quantity: u32,
}

fn main() {}
