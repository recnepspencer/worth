#[derive(worth_macros::WorthEntity)]
#[worth(name = "acme.order", name = "acme.purchase")]
pub struct Order {
    pub quantity: u32,
}

fn main() {}
