#[derive(worth_macros::WorthSchema)]
#[worth(entity = "acme.order", colour = "red")]
pub struct Order {
    pub quantity: u32,
}

fn main() {}
