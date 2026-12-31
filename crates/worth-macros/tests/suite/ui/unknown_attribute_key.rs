#[derive(worth_macros::WorthEntity)]
#[worth(name = "acme.order", colour = "red")]
pub struct Order {
    pub quantity: u32,
}

fn main() {}
