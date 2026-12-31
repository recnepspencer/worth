#[derive(worth_macros::WorthEntity)]
#[worth(version = 2)]
pub struct Order {
    pub quantity: u32,
}

fn main() {}
