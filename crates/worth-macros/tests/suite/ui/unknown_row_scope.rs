#[derive(worth_macros::WorthEntity)]
#[worth(name = "acme.order", scope = global)]
pub struct Order {
    pub quantity: u32,
}

fn main() {}
